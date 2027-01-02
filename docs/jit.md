# Just-in-time compilation

> Status: **a plan.** None of it is built. The document has two parts:
>
> | Part | Sections | Tells | When the plan is done |
> |---|---|---|---|
> | I | 1 to 8 | how the compiler works | stays, and tells what is there |
> | II | 9 to 12 | how it is built, phase by phase | goes |
>
> Part I is written as the compiler will be. Until a phase of Part II is done, what Part I
> tells of it is what is aimed at. The last step of the plan makes this document a plain
> description of the architecture, as the other documents are (§10, phase 5).

---

> **Part I: how it works**

## 1. At a glance

The VM starts every method in the interpreter loop ([architecture.md](architecture.md) §4).
A just-in-time compiler, a JIT, makes machine code of a method while the program runs. It
does that only for a method that runs often, a *hot* one. The interpreter runs the rest, and
the two hand a method over to each other in the middle of it.

```mermaid
flowchart LR
    BC["the bytecode<br/>of a method"] --> INT["the interpreter<br/>every method starts here"]
    INT -- "counts calls<br/>and loop rounds" --> HOT{"hot?"}
    HOT -- no --> INT
    HOT -- yes --> COMP["the compiler<br/>bytecode to machine code"]
    COMP --> CODE["compiled code<br/>of the method"]
    CODE -- "a call, a return,<br/>an exception" --> INT
    INT -- "the next call,<br/>loop round or return" --> CODE

    classDef now fill:#dff3e4,stroke:#1e8449,color:#000
    classDef new fill:#fde2e2,stroke:#c0392b,color:#000
    class BC,INT now
    class HOT,COMP,CODE new
```

Green is the interpreter, red is the compiler.

| | |
|---|---|
| **1 rule** | whenever the VM looks at a frame, the frame is right (§2) |
| **1 folder** | all of the compiler is in `src/vm/jit/` (§5) |
| **on by default** | `-Xint` turns the compiler off (§3) |
| **4 ways to run a work** | the performance tests run each work on this VM and on OpenJDK, with and without the compiler of each (§7) |

The words of this document:

| Word | Meaning |
|---|---|
| hot | run often: by the count of its calls and of the rounds of its loops |
| compiled code | the machine code the compiler made of one method |
| handler | the interpreter's own code for one bytecode instruction |
| to leave | compiled code returns to the interpreter loop, which goes on from the frames |
| to write back | to put the values that compiled code has in registers into the frame |
| poll | where a thread looks whether it was asked to stop ([threading.md](threading.md) §11) |

---

## 2. The one rule: the frame is the truth

Everything the VM knows of a method that runs is in its `StackFrame`
([architecture.md](architecture.md) §5.3): the locals and the operand stack in tagged slots,
the instruction it is at, the monitors it holds. Much of the VM reads it:

| Who looks at the frames | What for |
|---|---|
| the collector | the roots: the tagged slots, less the locals the method no longer holds ([garbage_collection.md](garbage_collection.md) §2) |
| an exception | the handler, by the instruction each frame is at, and the frames to unwind |
| a stack trace, `getCallerClass`, a dump of another thread | the method and the line of each frame |
| a `NullPointerException` | the instruction, for its helpful message |
| a return, an unwind | the monitor of a `synchronized` method, to release it |

A compiler usually keeps the values of a method in registers and in a machine frame of its
own. Then each reader in this table needs a second way to read: maps of references, tables
for unwinding, and data to build an interpreter's frame from a machine frame.

This compiler does not do that. It has one rule:

> **Compiled code works on the `StackFrame` the interpreter works on. Whenever the VM can
> look at a frame, the frame is right: its values and their tags are in its slots, and it
> is at the instruction it runs.**

```mermaid
flowchart LR
    subgraph ENGINES["two ways to run a method"]
        direction TB
        I["the interpreter"]
        C["compiled code"]
    end
    F["the StackFrame<br/>slots · tags · pc · monitors"]
    subgraph READERS["who reads a frame: nothing changes here"]
        direction TB
        GC["the collector"]
        EX["exceptions"]
        ST["stack traces"]
        MON["monitors"]
    end
    I <--> F
    C <--> F
    F --> GC & EX & ST & MON

    classDef now fill:#dff3e4,stroke:#1e8449,color:#000
    classDef new fill:#fde2e2,stroke:#c0392b,color:#000
    class I,F,GC,EX,ST,MON now
    class C new
```

The VM can look at a frame in four places, and nowhere else:

- compiled code calls the VM: a handler, or a function that allocates;
- a poll finds that the thread was asked to stop;
- compiled code calls another method;
- compiled code leaves.

Between two such places compiled code has its values in registers. At each of them it writes
back what changed:

```mermaid
sequenceDiagram
    participant R as registers
    participant F as the StackFrame
    participant VM as the VM
    Note over R: a loop runs with its values in registers
    R->>R: add, compare, branch
    R->>R: poll: nobody asks
    R->>R: add, compare, branch
    Note over R,VM: the next poll finds a request
    R->>F: write back the values, their tags, the pc
    R->>VM: poll()
    VM-->>F: the collector reads the roots of the frame
    VM-->>R: go on
    Note over R: the loop goes on, the values still in registers
```

**What is in registers.** What is on the operand stack, inside a block (`translate/mod.rs`,
`Code::held`). An instruction puts its result in a register, and the next one takes it from
there: nothing of it is read from the frame, and nothing is written to it. A value of two
slots is one value of 64 bits there. The code writes the slots to the frame, each with its
tag, at the four places, and where the block ends: a block is entered from more places than
one, so it starts with the operand stack in the frame. A check that fails leaves by a piece
of code of its own, beside the way that goes on, and only that piece writes. A local is
written to the frame by each instruction that writes it, and stays in its register until the
block ends: only the first read of it in a block reads the frame (`translate/registers.rs`).

What the rule buys:

| | |
|---|---|
| The collector, exceptions, stack traces, monitors | work as they are. They do not know that code was compiled. |
| Leaving compiled code | is possible at every instruction. The interpreter goes on from the same frame. |
| Entering it in the middle of a method | is possible at every loop. The values are in the frame already. |
| An instruction the compiler has no code for | is run by the interpreter's handler, called from compiled code. |
| An exception | is thrown by the interpreter. Compiled code leaves, and the interpreter runs the instruction that throws. |
| Maps of references in machine frames | are not needed. |
| A mistake in a write-back | is found by `-XX:+GCStressAtSafepoints`, as a missing root is found. |

What it costs:

- **A store for every value that changed**, at each place the VM can look. In a loop with no
  call that is the poll, and only when the poll finds a request.
- **A `StackFrame` for every call**, with its slots.
- **No method inside another, if the VM can look into it.** Code of two methods in one piece
  would need two frames where the VM looks (§8). A small method is inside the code of its caller
  as far as it needs no VM, and has no frame (§4.4).

JavaScriptCore and SpiderMonkey start the same way: their first compilers keep the frame of
their interpreters, for the same reasons.

---

## 3. From a method to its code

```mermaid
stateDiagram-v2
    direction LR
    state "interpreted" as Interpreted
    state "being compiled" as Compiling
    state "compiled" as Compiled
    state "interpreted for good" as Never
    [*] --> Interpreted
    Interpreted --> Interpreted : a call or a loop round is counted
    Interpreted --> Compiling : the count gets to the threshold
    Compiling --> Compiled : its code is made
    Compiling --> Never : its code is not to be made out
    Compiled --> Compiling : its code waited long for what was not found or not met
```

- **Counting.** The `FrameMethod` of a method has a counter. A call of the method adds to
  it, and so does a backward branch in it. A method with one long loop gets hot by its
  rounds.
- **Compiling.** The thread that gets to the threshold compiles the method, and then runs
  the code. Other threads interpret the method until the code is there.
- **Compiling again.** A method is compiled with what the interpreter has found of its
  constants by then. An instruction of a field, a class or a method that was not found goes
  by the handler, by a step that counts it (`runtime::step_that_waits`). When the code of a
  method has waited 256 times for each byte of the method, and as often as makes a method
  hot at the least, the method is looked at again: the waits have then taken about what
  new code takes to make. If the interpreter has found any of what the code waits for,
  the method is compiled again, and the new code is the code of the method from then on. A
  call that the VM makes for the code counts too (§4.4): that on an object of a class which
  the call had not met when the code was made, and that of a method inside whose instructions
  gave up. The method is compiled again if new code would have other methods inside, or call
  others by itself (`translate::called_in`). If there is nothing new, the method is left as it
  is, and its waits are counted anew. The frame that counted
  leaves the code, and is in the newest code from its next way in. Another frame that is in
  the old code goes on in it until it leaves. A method is compiled again two times at the
  most.
- **Running.** A frame notes when it is at a way in (§4.1): when it starts, when a call
  returned to it, when it caught an exception, and when a branch of it went backward. Only
  there the loop looks whether the method has code, and enters it. What it interprets, it
  interprets up to the next such place by one call (`Run::steps_until`), which asks only
  after a branch, a call, a return or a throw. A frame that was interpreted when its method
  got its code goes on in the code at its next loop round, or when a call returns to it.
- **Keeping.** Code is never freed, as no class is ever unloaded. The code that a method had
  before it was compiled again is kept too: a frame can be in it.
- **Not compiling.** A method with `jsr` or `ret`, or one whose operand stack the compiler
  cannot follow, stays interpreted. `reference_locals.rs` treats such code the same way.
- **Trying itself.** As the VM starts, the compiler compiles one small function and runs it. On a
  machine that does not run generated code, the VM interprets. It says so if `-Xjit` asked.

The options:

| Option | |
|---|---|
| `-Xint` | turns the compiler off: everything is interpreted |
| `-Xjit` | turns it on, as it is with no option: of use after an `-Xint` |
| `-Xcomp` | compiles every method before its first call. It is for tests: the whole suite then runs as compiled code. |
| `-XX:CompileThreshold=<n>` | how many calls and loop rounds make a method hot: 5,000 unless it says |
| `-XX:-Inline` | every call is made: no method is inside the code of its caller (§4.4) |
| `-Xlog:jit` | a line for each method compiled, and at the start the machine it compiles for |

A line of the log tells what became of a method, and the tests read it (§11):

```text
 [jit] Sum.sum(I)J: 5 blocks, 2 ways in, 14 in machine code, 0 by a function, 2 by the handler, 212 bytes, 0.3 ms
```

The line tells how far the compiler is. An instruction of a group that has machine code is
counted there, and every other one by the handler: the constants, the locals and the operand
stack are machine code since 1.3, and nothing goes by a function before phase 2. A method
that is not compiled has a line with the reason: `[jit] Sum.old()V: not compiled: a
subroutine at 12`. A method that is compiled again has one more line, which starts with
`again`: `[jit] again Sum.sum(I)J: 5 blocks, …`.

**Which is the default.** The compiler is on, and `-Xint` is the way to turn it off. The later
of `-Xint` and `-Xjit` counts. `-Xcomp` and the threshold say how the compiler works when it is
on. They do not turn it on again after an `-Xint`.

`-Xjit` is the name OpenJ9 has for the option. The others are HotSpot's.

---

## 4. What compiled code is

### 4.1 The shape of a compiled method

One method becomes one machine function. It gets what its calls of the VM need and the
number of the block to start at, and it returns when the method returns or when it leaves.

```mermaid
flowchart TD
    IN(["the loop enters:<br/>the frame, and the instruction it is at"]) --> SW{"which way in?"}
    SW -- "instruction 0" --> B0["block of the start"]
    SW -- "a loop head" --> B1["block of the loop"]
    SW -- "after a call" --> B2["block after the call"]
    SW -- "a handler" --> B3["block of the handler"]
    B0 --> B1
    B1 -- "loop round" --> POLL{"asked to stop?"}
    POLL -- no --> B1
    POLL -- yes --> PO["write back, poll()"] --> B1
    B1 --> CALL["a call of a method<br/>with no code"]
    CALL --> OUT
    B2 --> RET["the return"]
    B3 --> RET
    RET --> OUT(["leaves: the loop goes on<br/>from the frame on top"])

    classDef way fill:#e8eaf6,stroke:#3949ab,color:#000
    class IN,OUT way
```

**Ways in.** The loop can enter the code where the frame alone tells everything:

| Way in | When |
|---|---|
| instruction 0 | a call of the method |
| a loop head | a backward branch of a frame that was interpreted until now |
| after a call | the callee returned to this frame |
| a handler | an exception was caught in this frame |
| after an instruction the interpreter ran | the instruction threw nothing, and the frame goes on |

A return and an `athrow` are no way in, wherever they are: code that is entered there does
nothing but leave, and the loop does that one instruction for less. So the loop does not
come back to the code of a method that returns what its last call gave, and a method that is
one return has no way in at all. The loop finds the way in of a frame by one search among
the ways in of its method, which are few: it asks at every call and at every return.

**Ways out.** There is one. Compiled code leaves, and the loop goes on from whatever frame is
on top, as it does after every instruction it interprets:

| Why compiled code leaves | The frame on top is then |
|---|---|
| the method called one that has no code | the callee's |
| the method returned to the loop | the caller's, with the value on its operand stack |
| an instruction threw, and its frame does not catch it | the one with the handler, or none |
| a check failed: a null, a zero divisor, an index | its own, at the instruction. The interpreter runs it again and throws. |
| a method it called left | whatever the callee left on top (§4.4) |

Compiled code never throws and never unwinds by itself. An exception that the frame catches
by itself does not make the code leave: the handler of the interpreter leaves the frame at
its handler, and the code goes on at that block. A panic of the VM in a function that the
code called is kept until the code has left, and goes on from there: generated code has
nothing that tells how to unwind it.

### 4.2 Four kinds of instruction

| Kind | Instructions | What the compiler emits |
|---|---|---|
| **in machine code** | constants, locals, the operand stack, arithmetic, conversions, comparisons, branches, switches, returns; fields and array elements the interpreter has found; the constants of the constant pool that the interpreter has loaded; the methods of the JDK that the compiler knows (§4.4) | machine instructions, and nothing else |
| **by a small function of the VM** | `new`, the frame of a call, a cast of an object whose class has no place in the table of answers, the store of a reference in an array | a call with what the interpreter found once. No instruction is read and nothing is looked up. |
| **by the handler** | whatever the interpreter has not found yet; an `invokedynamic` that is no lambda, monitors, `athrow`, native and `synchronized` methods | a call of the interpreter's handler for the instruction. If the frame is still on top after it, the code goes on. If not, it leaves. |
| **not at all** | `jsr`, `ret` | nothing: the method stays interpreted |

The third row is what makes the compiler complete: it can compile every method, and what it
has no code for, the interpreter does for it. An instruction that is in that row only until
the interpreter has found what it names is counted there, and its method is compiled again
when its code has waited long (§3).

```mermaid
sequenceDiagram
    participant L as the interpreter loop
    participant C as compiled code
    participant H as a handler
    L->>C: enter at instruction 0
    Note over C: machine code
    C->>H: athrow, monitorenter, ldc …
    H-->>C: done, the frame is still on top
    Note over C: machine code
    C->>H: a call of a native method
    H-->>C: another frame is on top
    C-->>L: leaves
    Note over L: goes on from the frames
    L->>C: enter after the call
    Note over C: machine code
    C-->>L: leaves at its return
```

### 4.3 An example

```java
static long sum(int n) {
    long s = 0;
    for (int i = 0; i < n; i++) { s += i; }
    return s;
}
```

One round of the loop is ten bytecodes:

```text
  4: iload_3          i
  5: iload_0          n
  6: if_icmpge 20     out of the loop if i >= n
  9: lload_1          s
 10: iload_3          i
 11: i2l
 12: ladd
 13: lstore_1         s = s + i
 14: iinc 3, 1        i++
 17: goto 4
```

Compiled, it has `n`, `s` and `i` in registers for as long as nobody looks:

```text
 loop:   cmp   i, n                 ; iload_3, iload_0, if_icmpge
         b.ge  out
         add   s, s, i, sxtw        ; lload_1, iload_3, i2l, ladd, lstore_1
         add   i, i, #1             ; iinc
         ldr   t, [context, #stop]  ; the poll of the backward branch
         cbz   t, loop
                                    ; asked to stop: write s and i back to the frame,
                                    ; call poll(), and go on at loop
```

The listing is a sketch of what is aimed at, not what the code generator printed.

### 4.4 Calls

Compiled code calls compiled code, and nothing of the VM runs in between
(`translate/frames.rs`). The code of the caller makes the frame of the callee and calls its code on
the machine stack. The code of the callee takes its frame away at its return, leaves the value on the
operand stack of the caller, and returns.

```mermaid
sequenceDiagram
    participant L as the interpreter loop
    participant A as code of caller()
    participant B as code of callee()
    participant V as the VM
    L->>A: enter
    Note over A: is anything in the way?
    A->>A: make the frame of the callee
    A->>B: call
    B->>B: take the frame away, hand the value over
    B-->>A: returned
    Note over A: goes on after the call
    Note over A,V: something is in the way of another call
    A->>V: call the method of this constant
    V-->>A: returned, or leave
    A-->>L: leaves at its own return
```

The code asks for everything that can be in the way before it does anything. If something is, it
calls the function of the VM for the call or for the return (`runtime::call_static` and the three
beside it, `runtime::return_`), which does the same with all that the interpreter does.

| In the way of a call | In the way of a return |
|---|---|
| the thread is asked to stop, or has to look at the heap | the frame has had a monitor |
| no room for the frame, or not much: on the Java stack or on the machine stack | the frame is the first one of a run |
| the callee has no code yet, or the slots of the caller are not in the memory of the thread | the slots of the frame are not in the memory of the thread |
| the object of the call is null | the method is the constructor of `Object`, which notes an object with a finalizer |
| the instruction had met one class or two, and the object is of another; or the table has no method for its class | |

With a collection at every poll, every call goes by the VM, which counts it.

**What makes a call cheap.** A call with its return takes about 75 machine instructions.

- **One comparison for the first two rows.** The place where the next frame goes, the end of its
  slots and an eighth of what the machine stack has used are added up, which is one number for how
  far up the thread is on both stacks. The safepoint of the thread has the limit of it
  (`Safepoint::limit_of_calls`), beside the flag of a poll. A thread that is asked to stop, or whose
  objects made the heap overfull, gets a limit that every call is past. The limit allows as much
  as is safe for either stack (`thread_stack::limit_of_calls_by_code`), so a very deep recursion goes by
  the VM for the last part of its way: the VM asks for each stack by itself.
- **Where the next frame goes is in a register.** The code is handed the place, which is right after
  the frame of the method for as long as the method runs (`Code::next`). Each call and each return
  writes the place for the VM, and none reads it: the processor would have to wait for the write of the
  call before.
- **A call enters at the start.** The code asks for its first block before anything else. Only the
  loop enters at another one, which the code finds by its number.
- **Where the code of a method starts is one load away** (`FrameMethod::ENTRY_AT`), zero while the
  method has none.
- **A frame is a copy.** A method keeps the first eight words of a frame of it, as they are when it is
  called (`FrameMethod::FRAME_AT_ITS_START_AT`). The code copies them by four loads and four stores,
  and writes only where the slots are. A place with no frame in it says that it owns no slots and no
  monitors, so the code does not write that.
- **One flag for the return.** What is in the way of a return is noted in the frame when it happens
  (`left_to_the_vm`).
- **The value is there already.** The first locals of the callee are where the arguments were, on top
  of the operand stack of the caller. So the code of the callee writes what it returns to its own first
  slots, and tells how many they are by what it returns on the machine stack (`runtime::RETURNED`). The
  frame of the caller is not touched: its code knows how deep its operand stack is. Where the loop of
  the interpreter entered the code, it tells the frame (`StackFrame::got_back_from_a_call`).

- **A callee with no code.** The caller leaves, and the loop interprets the callee. When it
  returns, the loop enters the caller again after the call.
- **When the callee leaves, the caller leaves.** The code of a callee says whether it returned. It
  leaves without that whenever something else has to happen: it calls a method with no code, or it
  throws. The VM then looks at the frames (`runtime::back_from_a_call`). If the frame of the caller is on top,
  at the instruction after the call, the callee returned, and the caller goes on. If not,
  the caller leaves too, and so on down to the loop. The frames are right, so the loop goes
  on from them: it enters each caller again after its call, or finds the handler of the
  exception. The machine stack is only a faster way through the frames, given up whenever
  something else has to happen.
- **`invokestatic` and `invokespecial`.** The method is the one that the interpreter keeps
  for the constant of the instruction when the caller is compiled. `invokestatic` keeps it
  once its class is initialized. A call by a constant that no instruction has read yet goes
  by the handler, for every one of the four instructions.
- **The poll.** The limit of a call is out of reach when a poll is due (see above), so a recursion with
  no loop stops for the VM too. A call that the VM makes is counted as the interpreter counts an
  instruction.
- **`invokevirtual` and `invokeinterface`.** The method is the one that the interpreter
  keeps for the constant of the instruction and the class of the object
  ([architecture.md](architecture.md) §5.1). The code asks the object for its class, and calls the
  method of the first two classes that the instruction met by itself. For any other, the function of
  the VM looks the method up at each call (`runtime::call_virtual`, `runtime::call_interface`). A call that the function cannot make is made by the handler, from
  that function: on null, on an object of a class that the instruction has not met, and of
  a native method or a `synchronized` one. The code does not leave for it. Where the
  instruction has met one class or two, the code asks the object for its class first, and
  makes no call for a small method of such a class (see below).
- **The machine stack.** The check for room that `Engine::execute` makes is made by the VM at a call
  that is past the limit. A call with no room leaves: the loop then runs the callee with no
  machine frame, up to the end of the Java stack.
- **A method of the JDK that the compiler knows.** Some static methods are what the processor
  does by itself (`translate/known.rs`). `Double.doubleToRawLongBits` and the three beside it
  are no code at all, as a slot has a number by its bits. `sqrt`, `floor`, `ceil` and `rint`
  of `Math` and of `StrictMath` are one instruction each, whose result IEEE 754 tells to the
  last bit. `Object.getClass` is final, so the code knows it whatever the object is: what
  describes the object keeps the `Class` object of its class. `Thread.currentThread` is one load,
  as what the code is given has the thread, and `System.identityHashCode` is arithmetic on the
  number of the object. No call is made and no frame. Where an object is asked for its hash code
  and its class has no method of its own for that, the function of the VM for the call gives the
  same number.
- **The store of a reference in an array** is a call of a small function. It asks the type of the
  array, which keeps the classes that the interpreter found it to take. Where nothing is kept of
  the class, and where the store throws, the code leaves, and the interpreter does it.
- **A small method inside its caller.** A call makes a frame and takes it away, which is
  some 75 machine instructions. Where the method of a
  call is small, the code of the caller has the instructions of the method in itself, and no
  frame is made (`translate/inside.rs`). `-XX:-Inline` has every call made.

**It is a try, until it writes.** A method inside has no frame, and the VM cannot see it. Where its
instructions come to what fails, the code gives up: it makes the call that they stand for, with a
frame, from its start. That is right as long as they have only read.

**After that, its frame is made where it is needed.** The locals and the operand stack of the method
are in the slots where a frame of it has them. So the code can make the frame at any instruction:
it writes the slots that it has in registers, and the start of the frame, and does the same for each
method that this one is inside of. A method is planned before any of it is written
(`translate/plan.rs`), and the plan tells where a frame is made:

| Where | What the code does |
|---|---|
| a check fails after a write, or a block that is cold comes after one | makes the frames and leaves. The interpreter goes on in the newest frame |
| a call of a method that is not inside, a store of a reference to an array, a new array | makes the frames, does the instruction as in any code, and takes the frames away. What it has in registers stays there |
| a `new` | calls a function of the VM that looks at no frame (`runtime::instance_if_there_is_room`). Only if the heap has no room does it make the frames, for the collector |

Code that can make frames asks once, where it is entered, whether the two stacks have room for as
many as it ever makes at once (`frames::has_no_room_for_frames`). If not, it makes each call as if
no method were inside.

```mermaid
flowchart TD
    C["a call of a small method"] --> I["its instructions, and those of the methods it calls"]
    I --> R{"comes to"}
    R -- "its return" --> A["after the call:<br/>the result is in a register"]
    R -- "a check that fails, an object of a class<br/>that the call has not met, a cold block" --> W{"has it written<br/>anything?"}
    W -- "no" --> G["the call, with a frame, from its start"]
    W -- "yes" --> L["its frame, and the code leaves:<br/>the interpreter goes on in it"]
    R -- "an instruction that needs a frame" --> F["its frame, the instruction,<br/>and the frame is taken away"]
    F --> I
    G --> A
```

**Cold blocks.** A block is cold if it ends in a throw, if it names what no instruction has found
yet, as it never ran, or if it goes on to cold blocks only. What is in it does not matter: it is
not written, and counts for no size. So a method that checks its argument, and throws with a
message if it is wrong, is as small as what it does with a right one.

**Which methods are inside their callers.**

| The method | Why |
|---|---|
| is one that the code can tell: the one that the interpreter keeps for the constant of an `invokestatic` or of an `invokespecial`, or that of each class of object that an `invokevirtual` or an `invokeinterface` has met, if they are one or two | the first two name their method for good. A call on an object runs what the class of the object says, so the code asks for the class. |
| is no native method and no `synchronized` one | those need a frame |
| has branches that go forward only | with no loop there is no poll |
| has no `invokedynamic` but that of a lambda, and no monitor in its blocks that are not cold | they are left to the code of the method |
| needs few frames on any way through it | each costs about a third of a call, and the call has one for all of them |

| | The most |
|---|---|
| methods inside one another, for one call of the code | 8 (`MOST_DEEP`) |
| bytes of code of one method, its cold blocks not counted | 80 (`MOST_BYTES`) |
| bytes of code of the methods of one call, together. A method that is too much for it is called, in a frame | 200 (`MOST_BYTES_OF_A_CALL`) |
| frames that are made on one way through the methods of one call | 2 (`MOST_FRAMES`) |
| methods that are looked at for one call, also those that are not to have inside | 32 (`MOST_LOOKED_AT`) |
| bytes of code that the code of one method has inside, of all its calls | 2,000 (`MOST_BYTES_OF_A_METHOD`) |

**What cannot fail.** A constructor writes one field after the other, and each write asks for its
object. But the object is that of the method, which was asked for before the method began. The plan
follows the arguments of a method through its locals and its operand stack, and knows of each
whether an instruction has asked for it, and its class where that is known. A read or a write of a
field of an object that was asked for cannot fail, and a call on an object of a known class runs one
method with no question. So a constructor of three fields is inside its caller, and so is a chain of
setters that each return their object.

**Where the values are.** The instructions of the method count their slots from where the
arguments of the call are on the operand stack of the caller (`frame::Slots::inside`): its locals
are those slots, and its operand stack is above them. So each is written by the function that
writes it for any method, and what it puts is in registers. Where a block of the method ends, each
slot goes to a variable of the code generator, and the next block has it from there.

A method that throws does so in a frame of its own, after the code gave up or left: the exception
has that frame in its stack trace, and those of the methods that it called.

**A call on an object.** An `invokevirtual` or an `invokeinterface` runs the method of the
class of its object. An instruction that has met objects of one class or of two mostly
meets no other, and its constant keeps the method of each of those classes at hand
(`MethodRef::of_the_first_classes`). An object begins with the address of what describes it, which
is one for each class (`ClassKey`). So the code compares that address with the two of those classes,
and reads nothing of what is there:

```mermaid
flowchart TD
    C["a call on an object"] --> O{"the object"}
    O -- "null: no object" --> F
    O -- "an array" --> F
    O -- "an instance" --> K{"its class"}
    K -- "the first class at hand" --> I1["the instructions of<br/>the method of that class"]
    K -- "the second" --> I2["the instructions of<br/>the method of that class"]
    K -- "any other" --> F["the call, by the function of the VM:<br/>the result is in the frame"]
    I1 --> A["after the call:<br/>the result is in a register"]
    I2 --> A
    F --> A
```

- A class at hand whose method is not one to have inside goes the way of any other class.
  If no class at hand has such a method, the code only makes the call, with no question.
- A class that the instruction meets after the code was made goes the way of any other
  class: the code finds its method in a table (see below), or the function of the VM calls it. The code is
  right for every object.
- An instruction that had met three classes or more when its method was compiled asks for the
  method, and not for the class (see below).
- The ways come together after the call. The code has what was on the operand stack below
  the arguments in registers, as before the call, and what the method returned.

The constructor of `Object` is such a method. Where it returns, the interpreter notes an
object of a class with a finalizer. No object has one until a class that declares a
finalizer is loaded, which a flag tells. Once the flag is set, the code asks the class of the
object (`Layout::HAS_FINALIZER_AT`), and makes the call for one with a finalizer.

**A call on objects of many classes.** One call in the code of a stream or of a map meets objects of
dozens of classes, each with a method of its own. So a constant that was called by on objects of more
than two classes has a table of 128 places, by seven bits of the address of what describes the
object (`MethodRef::of_many_classes`). A place leads to a class and to its method:

```mermaid
flowchart LR
    O["the object"] --> L["what describes it:<br/>one for each class"]
    L -- "7 bits of its address" --> P["a place<br/>of the table"]
    P --> F["a class and its method<br/>(Found)"]
    F --> Q{"the class<br/>of the object?"}
    Q -- yes --> M["the method: how many slots<br/>its frame has, and its code"]
    Q -- no --> V["the VM makes the call,<br/>and writes the place"]
```

The code is made for no method: it asks the method that it found for what a frame of it has, makes the
frame, and calls its code. So it calls every method that the instruction meets, also those that come
after the code was made. Only the two methods that the most classes have can be inside the code: it
compares what it found with them first.

| The method | |
|---|---|
| one of the two that the most classes have, among those to have inside | its instructions |
| any other | a call that the code makes by itself |
| that of a class whose place another one has, or that has no code yet, and a native or `synchronized` one | the call by the function of the VM |

A method that is inside its callers is not called by them, so its calls are not counted
there, and it gets no code of its own by them.

### 4.5 Polls

Compiled code polls where the interpreter's count of instructions does not reach: at every
branch that does not go forward. A poll looks at two flags: that of the thread, which asks it
to stop, and that of the heap, which says that it is overfull. Only when one is set does the
code call the VM (`runtime::poll`), which writes the frame back. The flag of the thread is in its
safepoint, which the code finds by the context that it is handed.

| Why the code calls | What the VM does |
|---|---|
| the thread was asked to stop | stops it at once (`Safepoint::poll`), and collects if that is due (`gc::poll`) |
| the heap is overfull | counts the call as the interpreter counts an instruction, and polls at every 4,096th |
| `-XX:+GCStressAtSafepoints`: the compiler emits the call at every poll, with no look at a flag | the same count, unless the thread was asked to stop |

The count is there for a heap that is over its capacity with nothing to free: such a heap is
overfull again with each object that the VM makes for itself, and a loop that polled it at
each of its rounds would collect at each of them. A collection takes a millisecond or more,
and one at every round of every loop would take the suite hours under GC stress. The frame
is written back at each call, and the collector reads it where it runs.

The start of a method needs no poll of its own. A call by the handler is counted as an
instruction, and so is a call from code to code (`Run::call_of_compiled_code`): the thread
polls at every 4,096th.

### 4.6 What compiled code reads by itself

Generated code can read only memory whose layout is fixed:

| | For compiled code |
|---|---|
| a slot of a frame | a word for the tag, a word for the value |
| the slots of a frame | a pointer handed to the code. The slots do not move while the frame lives. |
| the frames of a run | `StackFrames` and `StackFrame` have a fixed layout. The code gets where each field is as it is made (`StackFrames::PLACES`), and where the frames are from the context. |
| the code of another method | a pointer at a fixed place, null until the method has code, read at each call: code that is made later is called from then on |
| the pc, the depth of the operand stack | not read: the compiler knows both at every instruction, and hands them to the VM with each call |
| the flag of a poll, and the limit of a call | in the safepoint of the thread, one load from what the code is handed |
| an object | one block: a pointer to what describes it, then its words. What describes it has its kind first, and for an instance the number of its words. Where it is tells the class of the object. An array has its length before its elements. |
| the table of the heap | a plain array of pointers to objects, one for each reference ([object_layout.md](object_layout.md) §1). The code gets where it is when it is made. |
| a static field | a word at a fixed place, read and written there once its class is initialized |

**An object is found once.** From a reference to a field are two loads, one after the other:
the slot of the reference, and the object. The code has to ask on the way whether there is an
object, and
whether it is an instance that has the field. It keeps what it found by the reference
(`translate/registers.rs`): where the object is, what describes it, and how many words it has at
the least. That stays right for as long as the code has the reference, as an object never moves
and lives while a frame refers to it. The next field of the object is one load.

| What the code knows | From | How long |
|---|---|---|
| where the object is, and its words | the first read or write of a field, a call on it, its `new` | until the block ends |
| the same of `this` | the entry of the code, for a method that never writes its first local. It is not null, and has the words of the class of the method, so nothing is asked. | in all of the method |
| the same of the object of a method inside | the call, which asked for its class | in all of the method inside |

Where two ways meet, the code goes on with what it knew before they parted.

**In which order other threads see it.** Java promises an order for the accesses to `volatile` fields
(JLS §17.4), and almost none for the others. The interpreter gives every access the strict order. In
compiled code each has the one that it needs (`Code::read_from_the_heap`, `write_to_the_heap`):

| The access | The order | On ARM | On x86-64 |
|---|---|---|---|
| a read or a write of a `volatile` field | all threads see one order of all of these | `ldar`, `stlr` | `mov`, and a fence after a write |
| a write of a reference to another field | what was written before it is seen before it | `stlr` | `mov` |
| a write of a number to another field or element | none | `str` | `mov` |
| a read of another field or element | none | `ldr` | `mov` |

- **Whoever finds a reference finds a whole object.** The VM writes the slot of an object and what
  describes it, the constructor writes the fields, and the reference is written after all of that. The
  thread that reads the reference goes on to the slot and to the object by what it read, and a
  processor does that in this order. So the `final` fields are there as well (JLS §17.5).
- **A read after a strict write waits** until the write is done if it is strict itself. That is why a
  plain field is read plainly: a write to memory that is in no cache would hold up every read after it.
- **The code can read a plain field once for two reads,** as Java allows, if there is no call, no
  `volatile` field and no write between them. A loop reads it again in each round, as it polls.

The rules for all generated code:

- **It never traps.** Every check is a branch, and a failed check leaves (§4.1). The VM has
  no signal handlers and gets none.
- **A function of the VM that it calls never unwinds into it.** It is `extern "C"`, and
  returns what happened.
- **A slot is read and written as 32 bits**, and a `long` is put together by arithmetic. The
  same code is then right on a big-endian machine. One thing goes by the order of the bytes:
  a slot that the code has whole in a register, as it lies in memory, gives its value by a
  shift (`frame::value_in_whole`).

### 4.7 Lambdas

An `invokedynamic` of a lambda or of a reference to a method calls no method handle
([architecture.md](architecture.md) §5.8). `translate/lambdas.rs` writes what the interpreter keeps
for its call site:

| The lambda | The machine code |
|---|---|
| captures nothing | the reference to its one object, as a constant |
| captures something | a call of the function that makes an instance (`runtime::instance_if_there_is_room`), and a store for each thing that it captures. If the heap has no room, the code leaves with the frame as it was, and the interpreter collects the heap and makes the object. |

A method with such an instruction can be inside its callers (§4.4). An `invokedynamic` of another
kind, as one that puts a string together, goes by the handler. So does one that no instruction has
run yet: it waits to be linked, and its method is compiled again when it was (§3).

---

## 5. Where the compiler lives

All of the compiler is in one folder, `src/vm/jit/`. The rest of the VM gets to it by one
door, and it gets to the rest of the VM by one file.

```mermaid
flowchart LR
    subgraph IN["what calls the compiler"]
        direction TB
        CLI["cli<br/>the options"]
        LOOP["execution_engine<br/>the loop"]
    end
    subgraph JIT["src/vm/jit/"]
        direction LR
        DOOR["mod.rs<br/>the door"]
        POL["policy.rs<br/>when to compile"]
        BLK["blocks.rs<br/>blocks, ways in"]
        TR["translate/<br/>bytecode to Cranelift"]
        CODE["code.rs<br/>code memory"]
        RT["runtime.rs<br/>what compiled code calls"]
    end
    subgraph OUT["what the compiler calls"]
        direction TB
        STEP["execution_engine<br/>one instruction, a poll"]
        DATA["heap, method_area<br/>a field, an element, new"]
    end
    CR["Cranelift"]
    CLI --> DOOR
    LOOP -- "count, enter" --> DOOR
    DOOR --> POL --> BLK --> TR --> CODE
    CODE -- "the code calls" --> RT
    TR --> CR
    CODE --> CR
    RT --> STEP
    RT --> DATA

    classDef now fill:#dff3e4,stroke:#1e8449,color:#000
    classDef new fill:#fde2e2,stroke:#c0392b,color:#000
    classDef ext fill:#fff3cd,stroke:#b7950b,color:#000
    class CLI,LOOP,STEP,DATA now
    class DOOR,POL,BLK,TR,CODE,RT new
    class CR ext
```

Green is the rest of the VM, red is the folder, yellow is the code generator (§6).

| In `src/vm/jit/` | What is in it | Names Cranelift |
|---|---|:---:|
| `mod.rs` | the door: the only functions the rest of the VM calls. Count a call, count a loop round, is there code to enter, enter it. | no |
| `policy.rs` | the counters, the threshold and the options: when a method is compiled, and when again | no |
| `blocks.rs` | the bytecode of a method as blocks, its ways in, the depth of its operand stack at every instruction | no |
| `translate/` | a block to Cranelift's intermediate code. One file for each processor of the interpreter: `constants.rs`, `loads.rs`, `stores.rs`, `stack.rs`, `math.rs`, `conversions.rs`, `comparisons.rs`, `control.rs`, `references.rs`, `extended.rs`. `known.rs` has the methods of the JDK that the compiler knows (§4.4). | yes |
| `code.rs` | the Cranelift module | yes |
| `memory.rs` | the memory of the machine code (§6) | yes |
| `runtime.rs` | the functions of the VM that compiled code calls: one instruction by its handler, a poll, a field, an element, `new`, the frame of a call. The code of a method as the method keeps it, and the loop of a run that enters it. | no |
| `frame.rs` | what compiled code knows of a frame: the layout of a slot | no |
| `log.rs` | `-Xlog:jit` | no |
| `both_ways.rs` | for the unit tests: a small method run by the interpreter and by its code (§11) | no |

Who wants to know how `iadd` is compiled looks in `translate/math.rs`, as its handler is in
`execution_engine/ops_math_processor.rs`.

What the rest of the VM has of the compiler is short enough to list:

| Outside the folder | What it has of the compiler |
|---|---|
| `execution_engine/engine.rs` | one question for a run: is the compiler on? A run with the compiler on has the loop of `runtime.rs`, which enters code. And the function for one instruction, which it shares with `runtime.rs`. |
| `FrameMethod`, in `stack/stack_frame.rs` | one field: what the compiler keeps for the method, its count and its code |
| `StackFrame`, in the same file | one note: the frame is at a way in |
| a call, a backward branch | one call each: count |
| `vm/mod.rs`, the log of the VM | one question: what keeps the code generator quiet in it |
| `stack/slot.rs` | the fixed layout of a slot |
| `vm/mod.rs` | the options of the command line, handed to the door as the VM starts |
| `Cargo.toml` | the feature `jit` and the crates of Cranelift |

The rules that keep it so:

- **One door in.** The rest of the VM calls the functions of `jit/mod.rs` and no others.
- **One file out.** Generated code calls the functions of `runtime.rs` and no others.
- **Cranelift stays in two places.** No type of Cranelift is named outside `translate/` and
  `code.rs`. Another code generator would change those two.
- **One place for `cfg`.** The compiler is a feature of the crate, `jit`, which is on by
  default so that `-Xjit` works in every build. Without the feature `mod.rs` has the same
  functions, and behind them neither `code.rs` nor `translate/`: the compiler is never on,
  and no method has code. No other file asks whether the feature is on.
- **One place for `unsafe`.** It is in `code.rs` and `runtime.rs`, as that of the heap is in
  its table ([design-decisions.md](design-decisions.md) §3).
- **CI holds the line.** It builds the VM without the feature too. A use of the compiler
  that went round the door does not build there.

---

## 6. The code generator: Cranelift

The compiler does not write machine code. It writes the intermediate code of
[Cranelift](https://cranelift.dev), which makes the machine code, puts the values in
registers and writes it to memory that `memory.rs` gives.

```mermaid
flowchart LR
    B["bytecode"] -- "blocks.rs" --> BL["blocks,<br/>ways in"]
    BL -- "translate/" --> IR["Cranelift's<br/>intermediate code"]
    IR -- "Cranelift" --> MC["machine code<br/>x86-64 · aarch64 · s390x"]
    MC -- "memory.rs" --> MEM["memory<br/>that can be run"]

    classDef ours fill:#fde2e2,stroke:#c0392b,color:#000
    classDef ext fill:#fff3cd,stroke:#b7950b,color:#000
    class B,BL,IR ours
    class MC,MEM ext
```

| | Cranelift | A compiler of our own | LLVM |
|---|---|---|---|
| x86-64, aarch64, s390x: all that CI runs | one compiler for the three | a backend to write for each | yes |
| Values in registers (§2) | has it | to write | has it |
| Written in | Rust | Rust | C++: a toolchain to build, hard on Windows |
| Time to compile a method | short: made for this | shortest | long |
| Quality of the code | good | plain | best |
| What it adds to the build | about 40 crates | little | very much |

Cranelift can verify the intermediate code of a function before it makes machine code of
it. What its verifier finds is a fault of `translate/`, not of a program, and it takes a
third of the time of a compile. So it runs in a build with debug assertions, which is every
build that CI tests and a debug build, and not in a plain release build (`code.rs`).

**The memory of the code** is in pieces of 2 MB (`memory.rs`). The code of a method is right after
that of the method that was compiled before it, at the start of a line of the cache. So a page has
the code of many methods, and a thread that writes code never writes to a line that another thread
runs. Code is never freed, as no class is ever unloaded.

```text
 a piece of 2 MB
 ┌──────────┬────┬─────────────────┬───────┬─────────────────────────┐
 │ method 1 │ 2  │ method 3        │ 4     │ no code yet: no memory  │
 └──────────┴────┴─────────────────┴───────┴─────────────────────────┘
```

A piece can be written to and run from the start, as the code cache of HotSpot can. The code of one
method is written while threads run that of another on the same page, so the page cannot change from
one to the other. On a Mac with an ARM processor a thread says by itself which of the two it does
(`MAP_JIT`): the thread that compiles writes, and the others run code meanwhile.

---

## 7. Performance tests

The performance tests run the same works four ways and print one table.

```mermaid
flowchart LR
    W["a work<br/>loop, field, call …"]
    W --> A["rusty-jvm<br/>-Xint"]
    W --> B["rusty-jvm<br/>no option"]
    W --> C["OpenJDK<br/>-Xint"]
    W --> D["OpenJDK<br/>no option"]
    A & B & C & D --> T["one table:<br/>the time of one round,<br/>four ways"]

    classDef ours fill:#fde2e2,stroke:#c0392b,color:#000
    classDef ref fill:#fff3cd,stroke:#b7950b,color:#000
    class A,B ours
    class C,D ref
```

| | Interpreted | Compiled |
|---|---|---|
| **rusty-jvm** | `-Xint` | no option |
| **OpenJDK**, the `java` of `JAVA_HOME` | `-Xint` | no option |

**The works.** Each is a loop around one thing a program does:

| Work | One round of it |
|---|---|
| `loop` | `s += i` |
| `field` | `p.y = p.x + i; s += p.y` |
| `static` | `counter += i; s += counter` |
| `array` | `a[i & 1023] = i; s += a[(i + 7) & 1023]` |
| `call` | `s += add(i, 1)` |
| `virtual` | `s += shapes[i & 1].area(i & 15)` |
| `new` | `kept = new Point(i, 1); s += kept.y`. The object is kept in a static field, so that no VM can do without making it. |
| `fib` | `fib(15)` |
| `sort` | 256 numbers filled in and sorted by `Arrays.sort` |
| `map` | `map.put(i & 1023, i); s += map.get(i & 511)` |
| `string` | `sb.setLength(0); sb.append(i).append('x')` |
| `start` | a program that does nothing, from the start of the process to its end |

**What is measured.**

| | |
|---|---|
| the time of one round | a run of *n* rounds, less a run of no rounds, by *n*. Each run is the quicker of two. The start of the VM is not in it. The compiling is. |
| the rounds | as many for each of the four ways as make the run a second longer than a run of none. A fast way runs more rounds: the test finds how many. The compiling of the methods of a work is then a small part of the run. |
| the clock | wall time, everywhere. Machine instructions as well on macOS, where `/usr/bin/time -l` counts them for a process. |
| a round too quick to tell | where a VM does two billion rounds in no time, it has found that it can do without them. The table says so, and compares nothing with it. |
| `start` | the whole run: what the compiler adds to a program too short to gain by it |

**What it prints.** Three tables: the time of one round, the time of a whole run that does
nothing, and the machine instructions of one round where they are counted. Each has a column
for every way, and then how far each way is ahead of the first:

```text
 | Work    | rusty-jvm,  | rusty-jvm, | OpenJDK,    | OpenJDK, | rusty-jvm, compiled | OpenJDK, …  |
 |         | interpreted | compiled   | interpreted | compiled | is ahead by         | is ahead by |
 | `loop`  |        … ns |       … ns |        … ns |     … ns |                 … × |         … × |
 | `field` |        … ns |       … ns |        … ns |     … ns |                 … × |         … × |
 …
```

**What it asserts.** One thing: no work is slower compiled than interpreted, on this VM. What
OpenJDK takes is printed, and nothing is asserted of it.

| A work is compared by | It is slower when a round compiled takes more than |
|---|---|
| its machine instructions, where they are counted both ways | 1.05 times what it takes interpreted. The count of a run is the same to a hundredth from one run to the next. The margin is for a work whose round is all calls and instructions of the heap: until phases 2 and 3 the code does those by the handlers, and such a work takes the same both ways. |
| its time, elsewhere | 1.25 times. A shared runner of CI gives two runs of one program times that differ by more than a tenth. |

`start` is not compared: a program that does nothing has nothing to gain by the compiler. The
threshold is set by it (§10, step 1.9). The tables are written before the assertion is made.

**Where it is, and how it runs.**

| | |
|---|---|
| the tests | `tests/performance.rs`, beside the integration suites. It runs OpenJDK the way they do (`tests/utils.rs`). |
| the works | one fixture, `tests/test_data/PerformanceWorks.java` |
| by hand | `cargo test --release --test performance -- --ignored --nocapture` |
| in an ordinary run of the tests | the measuring is skipped: it wants a quiet machine. What it stands on is tested: every work comes to the same here and on OpenJDK. |
| on a laptop | one process at a time, a second each: some minutes for the four ways |
| in CI | the job `performance`, in the runs at night and in those started by hand, as the GC stress job is. It measures a build without the checks of a debug build, and puts the tables in the summary of the run. Started by hand with `-f only=performance`, the workflow runs the checks of a pull request and this job, and none of its other jobs. |

---

## 8. What is not there

- **A larger method inside another.** Small methods are most of what Java calls. The code
  has one in itself only if the VM never looks into it (§4.4): one run of instructions that
  calls only such methods, makes no object and writes at the most once. A method with a
  branch, with a call on an object, with two writes, or with any other place where the VM
  looks would need two frames for one piece of code. And a call on an object, by `invokevirtual` or `invokeinterface`, that has met
  three classes or more is a call whatever its methods are.
- **Maps of references.** With them a call would write nothing back, as the collector would
  find a reference in a register's place on the machine stack. Cranelift has them.
- **Compiling by how the code ran.** A method is compiled again only for what the
  interpreter found since, and for the classes that its calls met since (§3). Nothing tells
  the compiler which branches of a method are taken, or which of the classes come often.
- **A compiler thread.** The thread that finds a method hot compiles it, and waits for it.
- **Freeing code.** It is kept for as long as the VM runs.
- **Allocation in place.** `new` calls the VM.
- **A call with no `StackFrame`.** Every call that is made has one.
- **Tracing.** An interpreted instruction can be traced, a compiled one cannot.

---

> **Part II: how it is built**
>
> This part is the plan and the record of the work. When a phase is done, its status in §10
> says so, and its steps stay. The last step of the plan (§10, phase 5) takes this part out
> and corrects Part I.

## 9. Where we start

### 9.1 What a bytecode costs today

```text
 one bytecode of a counting loop, in machine instructions

 rusty-jvm 0.7.0, interpreter   ████████████████████████████████████████████████  143
 HotSpot, interpreter           ███▌                                               10.4
 HotSpot, first compiler (C1)   ▎                                                   1.0
 HotSpot, both compilers        ▏                                                   0.4
```

| Work | rusty-jvm 0.7.0 | HotSpot, interpreter | HotSpot, C1 | HotSpot, C1 and C2 |
|---|---:|---:|---:|---:|
| `loop` | 143 | 10.4 | 1.0 | 0.4 |
| `field` | 168 | 8.9 | 0.8 | 0.4 |
| `array` | 149 | 7.6 | 1.2 | 0.8 |
| `call` | 173 | 14.7 | 0.7 | 0.4 |
| `virtual` | 177 | 14.6 | 3.3 | 1.0 |
| `new` | 299 | 20.4 | 1.5 | 0.2 |
| `fib` | 190 | 20.2 | 1.6 | 1.6 |

The numbers are machine instructions for one bytecode. The works are those of §7. `sort`,
`map` and `string` cost 169 to 258 here and 8 to 22 in HotSpot's interpreter.

What the table tells:

- **The interpreter is 9 to 20 times HotSpot's interpreter.** A part of that is the
  interpreter's own to win, with no compiler. Phase 0 measures where it goes.
- **Compiled code is ten times further on.** No interpreter gets there: it reads each
  instruction, finds its handler, and keeps every value in memory. Only a compiler does not.

<details>
<summary>How this was measured</summary>

| | |
|---|---|
| instructions | `/usr/bin/time -l`: the work, less the same run with no rounds. One run each. |
| bytecodes | counted by a build of the VM that counts them. The works run the same bytecode on both VMs. |
| rusty-jvm | the release build of 0.7.0. The rounds differ by the work: 500 of `fib`, 400 000 of `loop`. |
| HotSpot, interpreter | OpenJDK 26.0.2.1 with `-Xint`, the same rounds |
| HotSpot, C1 | `-XX:TieredStopAtLevel=1`, a hundred times the rounds, so that compiling does not weigh |
| HotSpot, C1 and C2 | no options, a hundred times the rounds |
| the machine | Apple M5, macOS 26.7.3, on AC power |

The counts of HotSpot are of the whole process: they have its compiler threads and its
collector in them.

</details>

### 9.2 What was tried of Cranelift

A test program of 90 lines, on the laptop (macOS, Apple silicon), with `cranelift-jit`
0.139.1:

| Question | Answer |
|---|---|
| Does code it generates run? | **Yes.** A function was compiled, called, and returned the right sum. |
| Can the code call a function of the VM, and hand over where its frame is? | **Yes.** The function read a value out of the frame of the code. |
| Does it tell where a reference is in a machine frame? | **Yes**: "an `i32` at `sp+0`". The plan does not need it (§2). It is there for later (§8). |
| What does it add to a build? | 34 seconds for a clean build on four cores. The test program is 3.3 MB. The VM is 4.6 MB today. |
| Which Rust does it need? | 1.98. `Cargo.toml` says 1.80 today, and CI builds with the stable toolchain. |
| Has it the backends? | **Yes**: the features `x86`, `arm64`, `s390x` and `riscv64`. |

What 0.5 tried on CI, with the code generator in the VM:

| Question | Answer |
|---|---|
| Does generated code run on Windows, and on Linux on x86-64? | **Yes.** The VM generates its small function and runs it there, in the unit tests and when a program turns the compiler on, with JDK 25, 26 and 27. |
| Does it run on s390x under QEMU, as the big-endian job of CI runs? | **Yes.** The image of that job has to have the Rust that Cranelift needs, and says so (`RUST_AT_LEAST` in its Dockerfile). |
| Can one thread compile while others run code that was compiled before? | **Yes.** A unit test has two threads generate functions while three run one that was generated before. It passes on every machine of CI, the emulated one among them. |

---

## 10. The plan

```mermaid
flowchart LR
    P0["Phase 0<br/>foundations"] --> P1["Phase 1<br/>the compiler:<br/>values in the frame"]
    P1 --> P2["Phase 2<br/>the heap without<br/>the handler"]
    P2 --> P3["Phase 3<br/>calls without<br/>the loop"]
    P3 --> P4["Phase 4<br/>values in<br/>registers"]
    P4 --> P5["Phase 5<br/>the default:<br/>-Xjit to -Xint"]
    P0 --> L["Layout track<br/>an object in one block"]
    L -.-> P2

    classDef phase fill:#e8eaf6,stroke:#3949ab,color:#000
    classDef track fill:#fff3cd,stroke:#b7950b,color:#000
    classDef last fill:#dff3e4,stroke:#1e8449,color:#000
    class P0,P1,P2,P3,P4 phase
    class L track
    class P5 last
```

| Phase | What is new | To turn it on | Aim, in instructions for a bytecode | Pull requests | Status |
|---|---|---|---|:---:|---|
| 0 | nothing runs compiled yet: the performance tests, the folder and its door, counters, options, Cranelift on every platform | | set by the profile | 5, and those of the profile | done. 0.1 is merged ([#1122](https://github.com/hextriclosan/rusty-jvm/pull/1122)). 0.2 is merged, with one pull request for each thing taken out: the loop ([#1123](https://github.com/hextriclosan/rusty-jvm/pull/1123), [#1124](https://github.com/hextriclosan/rusty-jvm/pull/1124)) and the classes of `new`, `checkcast` and `instanceof` ([#1125](https://github.com/hextriclosan/rusty-jvm/pull/1125)) are merged, as are the types of arrays ([#1130](https://github.com/hextriclosan/rusty-jvm/pull/1130)) and the calls through method handles ([#1136](https://github.com/hextriclosan/rusty-jvm/pull/1136)). `Method.invoke` took 90,000 machine instructions a call. Merged for it: the reason of a run of the interpreter is put into words only for the log ([#1139](https://github.com/hextriclosan/rusty-jvm/pull/1139)), and a call by reflection or by a handle runs what the class of the object has for the method ([#1140](https://github.com/hextriclosan/rusty-jvm/pull/1140)), a fault of the results found on the way. A call of a handle no longer parses the descriptor it is written with: the constant of the call keeps which of its arguments are references ([#1142](https://github.com/hextriclosan/rusty-jvm/pull/1142)), which took 12,800 instructions off a `Method.invoke` through handles. `Reflection.getCallerClass` reads what it goes by off the frames, where it was kept the first time ([#1143](https://github.com/hextriclosan/rusty-jvm/pull/1143)), which took another 11,000 off. The native of `Method.invoke` opens the boxes of its arguments by itself, by the descriptor of the method, and finds the `valueOf` of a result once ([#1144](https://github.com/hextriclosan/rusty-jvm/pull/1144), merged): a call by the native goes from 70,200 to 53,400, and a call through handles stays at 57,700. That work found faults of the results in the native, which the JDK calls by until a program uses a lambda or joins strings with `+`. #1144 corrects the arguments: a box given for a wider type passed a wrong value, and nothing refused a wrong argument, a wrong number of arguments or an object of another class. The native now initializes the class of the method and wraps what the method throws in an `InvocationTargetException` ([#1145](https://github.com/hextriclosan/rusty-jvm/pull/1145), merged), at no cost for a call. A stack trace element tells the module of its class, the version of the module and the name of the class loader, so a line of a stack trace of a class of the JDK starts with `java.base/` ([#1146](https://github.com/hextriclosan/rusty-jvm/pull/1146), merged). A stack trace leaves out the frames that the reference JVM hides, those of the classes of lambdas and of method handles and of the methods of the JDK marked `@Hidden`, and a class that the JDK defines for another one is of its module; with both, a wrong argument of `Method.invoke` gives an `IllegalArgumentException` also after `java.lang.invoke` is in use ([#1147](https://github.com/hextriclosan/rusty-jvm/pull/1147), merged). Found on the way, not planned yet: a stack trace has 32 frames at most where the reference JVM keeps 1,024; an uncaught exception ends in an empty line; `Class.isHidden()` is false for a hidden class; the reference JVM has `java.lang.invoke` in use from its start (HotSpot initializes `MethodHandleNatives` before the module system), so it never calls by the native of reflection in a program, and this VM does until the first lambda. `Float.intBitsToFloat` was missing, and stopped the VM where the JDK goes by it ([#1148](https://github.com/hextriclosan/rusty-jvm/pull/1148), merged). `Unsafe` reads, writes and compares and sets by the object and the offset alone, with no name ([#1149](https://github.com/hextriclosan/rusty-jvm/pull/1149), merged): an operation of `AtomicInteger` goes from 14,300 machine instructions to 8,500 and one of `AtomicLong` from 16,100 to 9,700, and a comparison of two arrays of 64 bytes from 109,300 to 97,400. The profile of that work found two larger costs. The first: a constant that `ldc` loads was looked up at each load, by the name of the class and the index, in two hash tables behind a lock, about 460 instructions where a simple instruction takes 80. Now it is kept with the class by the index of the constant, as the fields and the methods are ([#1150](https://github.com/hextriclosan/rusty-jvm/pull/1150), merged): a load and a store go from 540 instructions to 192, the comparison of arrays from 97,400 to 86,000, and an access of a `ByteBuffer` from 43,900 to 40,900. The second: an access by a `VarHandle` read the descriptor of its call into types twice at each call, and read its handle by the names of the fields. Now the types are kept with the constant of the call, and the handle is read by where its fields are ([#1151](https://github.com/hextriclosan/rusty-jvm/pull/1151), merged): an `AtomicReference.compareAndSet` with a `set` goes from 45,400 to 26,100. Two thirds of what is left is a run of the interpreter of its own for the Java method of the access: such a run makes a stack of frames of its own each time, which is also what the box of a result costs a `Method.invoke` by the native; a thread could keep that stack for its next run. The rest of the profile, one instruction at a time. `tableswitch` made a vector of its whole table at each run, and `lookupswitch` went through its pairs one by one. Both kept where to go in 16 bits, so a case more than 32,767 bytes of code from its switch stopped the VM. Now a switch reads only what its key needs, where it is in the code, and finds a key among pairs by halves ([#1152](https://github.com/hextriclosan/rusty-jvm/pull/1152), merged): a round of a loop with a `tableswitch` goes from 1,030 instructions to 497, and one with a `lookupswitch` of 40 keys from 2,048 to 728. `aastore` copied the name of the class of the array and that of the object at each store, and compared the names of the classes above the object. Now the type of an array keeps what it takes, by the class of the object, as a constant keeps the answer of a cast ([#1153](https://github.com/hextriclosan/rusty-jvm/pull/1153), merged): a store into a `String[]` goes from 1,755 instructions to 517, and one into an array of an interface from 6,300 to 530. A copy of an array that asks about each element asks the same way: 16 elements go from 19,000 to 8,000. Found on the way: `System.arraycopy` of 16 ints takes 3,560 instructions, of which a native call is 1,480; it copies the names of the classes of both arrays at each call. A throw copied the name of the class of the exception twice, and compared it with the names that the handlers catch, class by class. It kept the pc of a handler in 16 bits with a sign, so a handler in the second half of a large method stopped the VM. Now an entry of an exception table keeps what it catches, by the class of the exception ([#1155](https://github.com/hextriclosan/rusty-jvm/pull/1155), merged): a throw and a catch of an exception that is there already go from 2,080 instructions to 670. To make an exception was the larger cost: `new RuntimeException()` took 37,900 instructions, 22,000 of them for its stack trace. Each frame was looked up by the names of its class and of its method, and went into five arrays, and a trace had 32 frames at most. Now the backtrace is one array of longs, two for a frame, read off the frame with no name looked up; the names are read when somebody asks for the elements of the trace. With that a trace has up to 1,024 frames, as on the reference JVM ([#1156](https://github.com/hextriclosan/rusty-jvm/pull/1156), merged): `new RuntimeException()` goes to 16,100 instructions, and a `NullPointerException` of the VM that is caught from 50,600 to 26,500. What is left of an exception is its Java code: three constructors, a synchronized `fillInStackTrace` and the call of its native. The call of a handle, in two parts. Its first part: a class was found by its id in a `DashMap`, for the class of each object whose name the VM asks for and for the class behind each mirror. Now a class is at the place of its id in a table that only grows ([#1157](https://github.com/hextriclosan/rusty-jvm/pull/1157), merged): a call of a handle of a static method goes from 4,140 instructions to 3,770, and a `Method.invoke` through handles from 56,600 to 54,700. Its second part: the kind of a handle was told by a copy of the name of its class, the class of a static method was asked whether it is initialized at each call behind a lock, the arguments were copied twice, and a count was taken on the class and on the method. Now the class that a handle has two places below `Object` tells its kind, a class that is initialized says so by itself, and the class, the method and the arguments are used where they are ([#1158](https://github.com/hextriclosan/rusty-jvm/pull/1158), merged): a call of a handle of a static method goes to 2,510 instructions, one of a virtual method from 4,840 to 2,960, a `Method.invoke` through handles to 49,100, and `"a" + i` from 83,000 to 80,000. Faults of the results found on the way and corrected there: a handle of a member of an object that was called on `null` stopped the VM, and so did a handle of a class that the VM had no case for (`MethodHandles.identity`, `constant`). Not corrected: `MethodHandle.invoke` does not convert or collect its arguments. 0.3 is merged ([#1159](https://github.com/hextriclosan/rusty-jvm/pull/1159)): the body of the loop is a function of a run, `Run::step`, with its poll, what it notes in the frame and what it does with an error. It costs an instruction nothing: a round of an empty loop is 426 machine instructions before and after. For that the run owns nothing that has to be given back. With the value of the last frame and the span of an instruction in it, every exit of the loop dropped the run through its address, the loop had it in memory and not in registers, and an instruction cost 5% more. 0.4 is merged ([#1160](https://github.com/hextriclosan/rusty-jvm/pull/1160)): the folder `src/vm/jit/` with its door, the options and the counter of a method. With `-Xjit` a frame that starts and a branch that goes backward add one to the count of their method, and `-Xlog:jit` names a method when its count gets to the threshold. Nothing is compiled. Without `-Xjit` each of the two is the test of one flag: a round of an empty loop is 426 machine instructions before and after, a call of a static method 1,375 and 1,376, and a call of a virtual method 1,704 and 1,710. With `-Xjit` a round of a loop of a method that is hot already is 439. Left of the profile, before 0.5. `System.arraycopy` copied the names of the classes of both arrays at each call, and its elements by way of a vector. Now it goes by the types of the two arrays, and an element goes from one array to the other at once ([#1161](https://github.com/hextriclosan/rusty-jvm/pull/1161), merged): a copy of 16 ints goes from 3,980 instructions to 2,610, one of 1,024 bytes from 11,600 to 6,320, and one that asks about each of 16 references from 8,510 to 3,360. What is left of a copy of one element, 2,540, is the call of the native. Found on the way, not planned yet: a copy of bytes goes byte by byte, 3.7 instructions a byte, where a copy by words would take an eighth of that for two places that lie alike in a word. The run of the interpreter of its own, which each call of the VM into Java starts, made a stack of frames at each start: the vector of the frames, the slots of each frame, and the vector of the slots that are kept. Now a thread keeps the segment of a run that has ended for its next run ([#1162](https://github.com/hextriclosan/rusty-jvm/pull/1162), merged): an `AtomicReference.compareAndSet` with a `set` goes from 24,900 instructions to 22,900, a `Method.invoke` by the native from 52,700 to 49,200, a `NullPointerException` of the VM that is caught from 27,500 to 22,100, and the start of the VM from 1,740 million to 1,725 million. What is left of an access through a var handle is the Java code of the access: a profile has the start and the end of its run at about 5% of the access. Found on the way, not planned yet: `Class.isInstance`, which the Java code of such an access calls, compares the names of the classes, 7% of the time of the operation. With that the profile of 0.2 has nothing left that is planned. Three faults of the results that the work of 0.2 found are corrected before 0.5. The first: `Array.newInstance(Class, int...)` stopped the VM, as its native was not there, and `Array.newInstance(Class, int)` made an array of `void` and stopped the VM for no component type and for one of 255 dimensions ([#1163](https://github.com/hextriclosan/rusty-jvm/pull/1163), merged). The second: `Class.forName` found no class of arrays by its name, `[I` or `[Ljava.lang.String;`, with a class loader, and `Class.forName("I")` gave `int.class` and `Class.forName("Ljava.lang.String;")` gave `String.class` ([#1164](https://github.com/hextriclosan/rusty-jvm/pull/1164), merged). The third: `MethodHandle.invoke` called a handle as `invokeExact` does, with no conversion, and `invokeExact` with other types than the handle has gave a wrong value or stopped the VM. Now a place in the code that calls a handle keeps the `MethodType` of its own types, and a handle whose type is another object is converted by `asType` for `invoke` and refused for `invokeExact` ([#1165](https://github.com/hextriclosan/rusty-jvm/pull/1165), merged): the look costs a call 30 to 50 instructions of some 3,000, and a call that is converted takes 16,000. 0.5 is merged ([#1166](https://github.com/hextriclosan/rusty-jvm/pull/1166)): the feature `jit` with the crates of Cranelift 0.139.1, `rust-version` 1.98, and `jit/code.rs` with the code generator for the machine of the VM. With `-Xjit` the VM makes the generator ready and has it try itself: it generates a function that adds two numbers, and runs it. `-Xlog:jit` then tells the machine. A VM that has no generator, or a machine that does not run what it generates, tells so on the standard error and interprets. The release binary grows from 4.7 MB to 7.4 MB. A start costs the same without `-Xjit`, and 13 million machine instructions more of 1,721 million with it. The pull request job of CI builds the VM without the feature too, and runs the tests of the compiler on that build. Generated code runs on every machine of CI, s390x under QEMU among them, and one thread generates code while others run code (§9.2). With that phase 0 is done. The layout track is merged: L.1 ([#1132](https://github.com/hextriclosan/rusty-jvm/pull/1132)), L.2 ([#1133](https://github.com/hextriclosan/rusty-jvm/pull/1133)) and L.3 ([#1134](https://github.com/hextriclosan/rusty-jvm/pull/1134)). |
| 1 | the compiler. Simple instructions in machine code, the rest by the handler. | `-Xjit` | `loop`: about 5, from 143 | 9 | done. 1.1 is merged ([#1167](https://github.com/hextriclosan/rusty-jvm/pull/1167)): `jit/blocks.rs` cuts the code of a method that got hot into blocks, with its ways in and the depth of its operand stack at every instruction, and `-Xlog:jit` tells the blocks and the ways in. The walk over the instructions is the one of `reference_locals.rs`, now in `execution_engine/bytecode.rs`. Under `-Xjit -Xcomp` a start has some 2,400 methods cut, with JDK 25 and with JDK 26, and none is refused. 1.2 is merged ([#1168](https://github.com/hextriclosan/rusty-jvm/pull/1168)): the first compiler. `jit/translate/` makes one machine function of a method. It does every instruction by the function of 0.3 (`runtime::step`), goes on at the next instruction or at the block where the frame is, and leaves when another frame is on top. A run with the compiler on has a loop of its own (`runtime::run`), which enters the code of a method where a frame says that it is at a way in. Nothing is in machine code yet, so compiled code is slower than the interpreter: a round of an empty loop takes 802 machine instructions where the interpreter takes 425, and a call of a static method 2,229 for 1,364. A method takes 8 microseconds an instruction to compile in a release build, and 47 bytes of machine code an instruction: a start under `-Xjit -Xcomp` compiles 2,452 methods in 0.75 s. Without `-Xjit` an instruction costs about 1% more than before: a round of an empty loop is 425 machine instructions for 421, and a call of a static method 1,365 for 1,354. About five instructions of a call are the note that a frame is at a way in. The rest is how rustc lays out the interpreter loop, which changes by as much with code that the loop does not run: a round of the same empty loop took 424, 425, 427 and 430 in four builds of this step. CI has the four runs of §11, and a way to start them alone. Found on the way, not planned yet: a start under `-Xjit -Xcomp` takes 211 MB at its peak where an interpreted one takes 74 MB, for 4.3 MB of machine code; a debug build compiles a method fifteen times as slowly as a release build, so a test under `-Xcomp` takes 30 s there. 1.3 is merged ([#1169](https://github.com/hextriclosan/rusty-jvm/pull/1169)): the first machine code. The constants that an instruction has in itself, the loads and the stores of a local, and the instructions that move what is on the operand stack read and write the slots of the frame where they lie (`translate/constants.rs`, `loads.rs`, `stores.rs`, `stack.rs`, and `jit/frame.rs` for where a slot is). The code gets where the slots of the frame are. It does not keep the pc of the frame, nor the depth of its operand stack, while it runs its own instructions: `runtime::step` gets both with each call, and writes them to the frame before the VM looks at it. A load or a store of a local that the frame does not have is left to the handler, and a frame is entered only with its operand stack as deep as the blocks have it. Of the 91,035 instructions that a start under `-Xjit -Xcomp` compiles, 44,576 are machine code now. A round of an empty loop goes from 807 machine instructions to 578, where the interpreter takes 429; a round that moves a value between two locals from 1,076 to 584, where the interpreter takes 580; a round with an `iadd` from 1,365 to 743, and a call of a static method from 2,228 to 1,674. The start under `-Xjit -Xcomp` takes 0.73 s for 0.86 s, and 3.6 MB of code for 4.3 MB. Found on the way, and the largest cost that the interpreter had left: each handler has a `trace!` of the `tracing` crate, which cost about 15 machine instructions a bytecode in a release build with the log off. It was also what the layout of the loop by rustc turned on: the address of the level of the log is one of the values that the loop kept in a register, or made again at each of 127 uses. Now a build without debug assertions leaves the trace events out, by the feature `release_max_level_debug` of that crate ([#1170](https://github.com/hextriclosan/rusty-jvm/pull/1170), merged): a round of an empty loop is 355 machine instructions for 430, a round with an `iadd` 609 for 744, a read of a field 706 for 825, and a call of a static method 1,209 for 1,367. Compiled code gets what its handlers get: a round of an empty loop is 532 for 573. The cost is that a plain release build no longer traces its instructions under `RUST_LOG=trace`. A debug build does, and so do the release builds of CI, which keep their debug assertions: only the performance job of CI measures the build that a user has. 1.4 is merged ([#1171](https://github.com/hextriclosan/rusty-jvm/pull/1171)): the arithmetic of `int` and `long` in machine code (`translate/math.rs`), with the first check of the code. A divisor of zero makes the code leave: `runtime::leaves_at` writes the pc and the depth back, with nothing of the instruction done, and the interpreter does the instruction and throws. The least number by -1 is answered with no division, as some machines trap for it. A `long` is put together from its two slots by arithmetic, and taken apart the same way. A round of a loop with an `iadd` goes from 685 machine instructions to 549, where the interpreter takes 609: the first work that is faster compiled. One with an `idiv` goes from 688 to 560, and one with a `ladd` from 715 to 576. What is left of such a round is its branch and its `iinc`, which go by the handler until 1.7 and 1.8. 1.7 is merged ([#1172](https://github.com/hextriclosan/rusty-jvm/pull/1172)): comparisons and branches in machine code (`translate/comparisons.rs`, `control.rs`), and the poll. A branch goes to the code of the block that starts where it goes. One that does not go forward looks at the flag of its thread and at that of the heap first, and calls `runtime::poll` when one is set. The count of a loop round and the note of a way in, which the interpreter leaves at a branch backward, are not made in machine code: the method is hot, and its frame is in its code. A round of an empty loop goes from 537 machine instructions to 176, where the interpreter takes 355; one with an `iadd` from 549 to 193, where the interpreter takes 608; one with a comparison of two `long`s from 930 to 212, and one with a read of a field from 854 to 484. What is left of a round is its `iinc`, one call of the handler, until 1.8. Of the 91,035 instructions that a start under `-Xjit -Xcomp` compiles, 50,554 are machine code. The plan changed in one place: under `-XX:+GCStressAtSafepoints` the VM collects at every 4,096th poll of compiled code, and not at each (§4.5). 1.8 is merged ([#1173](https://github.com/hextriclosan/rusty-jvm/pull/1173)): `tableswitch` and `lookupswitch` (`translate/control.rs`), `iinc` (`math.rs`), and the extended instructions (`extended.rs`): the forms that take a local by two bytes, `ifnull`, `ifnonnull` and `goto_w`. A switch is the switch of the code generator, which makes a table of jumps or comparisons by halves by what the keys are; a case that does not go forward polls, as a branch does. With that a loop that counts has no call of the interpreter left. A round of an empty loop goes from 178 machine instructions to 31, where the interpreter takes 359: six for a bytecode, its poll among them. A round with an `iadd` goes from 193 to 44, where the interpreter takes 618; one with a `tableswitch` from 593 to 54, one with a `lookupswitch` of 40 keys from 704 to 78, and one with a read of a field from 485 to 339. Of the 91,035 instructions that a start under `-Xjit -Xcomp` compiles, 51,599 are machine code. What goes by the handler now is the heap, the calls and the returns, which are phases 2 and 3, and the arithmetic of `float` and `double` and the conversions, which are 1.5 and 1.6. The interpreter itself got about 1% slower again with no line of the change on its way, a round of an empty loop 359 for 355, and this time the two builds told why: the look at the thread's own state at the start of the loop function was part of that function in the one and a call in the other, and rustc laid the whole loop out by it. Now the loop is a function of its own (`Engine::interpret`, never made part of its caller), and what the thread holds in flight is handed to it. The interpreter costs what it did before the change, to a machine instruction. 1.5 is merged ([#1174](https://github.com/hextriclosan/rusty-jvm/pull/1174)): the arithmetic of `float` and `double` in `translate/math.rs`. The machine does the sum, the difference, the product, the quotient and the change of sign as Java has them, with the infinities, NaN and the two zeros, and no check goes with any. It has no instruction for the remainder: `frem` and `drem` call `runtime::frem` and `runtime::drem`, which are the operation that the handler goes by, and the log counts them as done by a function, the first of that kind. A round of a loop with a `dadd` goes from 212 machine instructions to 72, where the interpreter takes 656. 1.6 is merged ([#1175](https://github.com/hextriclosan/rusty-jvm/pull/1175)): the fifteen conversions in `translate/conversions.rs`. A `float` or a `double` that is too large for an `int` or a `long` becomes the largest number of the type, and NaN becomes zero, by the conversion of the code generator that saturates. With that the instructions that work on the slots of a frame alone are all machine code: what goes by the handler is the heap, the calls and the returns, of phases 2 and 3. Before 1.9, a change that its measuring asked for is merged ([#1176](https://github.com/hextriclosan/rusty-jvm/pull/1176)): the works `new`, `fib` and `map` were slower compiled than interpreted, by 6.4%, 0.5% and 7.0% of their machine instructions, as a call and a return each entered the code anew. The loop now finds the way in of a frame by one search, where it made three, and a return or an `athrow` is no way in. `fib` and `map` are faster compiled, by 6.3% and 0.8%, and `new` is 1.2% slower: its round is two calls and four instructions of the heap, which phases 2 and 3 take off the handler. A second change that the measuring asked for is merged ([#1177](https://github.com/hextriclosan/rusty-jvm/pull/1177)): with the compiler on, the loop called the function for one instruction for every instruction that it interpreted, and code that was not compiled took 26% to 57% more machine instructions than with no compiler. Now the loop interprets up to the next place where it can enter code by one call (`Run::steps_until`), and such code takes 10% to 15% more: the count of its calls and loop rounds. A run that does nothing took 7.9% more with the compiler on and the threshold of 1,000, and takes 5.5% more; with a threshold of 5,000 or 10,000 it takes what it takes interpreted. 1.9 is merged ([#1178](https://github.com/hextriclosan/rusty-jvm/pull/1178)): the performance tests run this VM with `-Xjit` as their fourth way, and assert that no work is slower compiled than interpreted (§7). The threshold is 5,000, where it was 1,000. To compile a method takes a fifth of a millisecond, which is 4.8 million machine instructions, and a program that does nothing, 1,667 million interpreted, takes 1,758 with a threshold of 1,000 (37 methods compiled), 1,693 with 2,000 (21), 1,657 with 5,000 (5), 1,665 with 10,000 (4) and 1,682 with 20,000 (3). What a round takes compiled, for what it takes interpreted, by the machine instructions on a laptop: `loop` 0.12, `array` 0.39, `sort` 0.60, `field` 0.61, `static` 0.65, `call` 0.71, `virtual` 0.73, `string` 0.84, `fib` 0.93, `map` 1.00 and `new` 1.02. The works of the heap and of the calls gain the least, and `map` and `new` nothing: phases 2 and 3 are for them. After it, the runs of the measuring test are a second long, where they were a third of a second: on a runner of CI a round of `map` compiled took 1.24 times what it takes interpreted, a hair under the 1.25 at which the test fails, as the compiling of its 19 methods was a large part of so short a run. |
| layout | an object in one block | nothing: it is for every program | two loads fewer to a field | 3 | merged: L.1 ([#1132](https://github.com/hextriclosan/rusty-jvm/pull/1132)), L.2 ([#1133](https://github.com/hextriclosan/rusty-jvm/pull/1133)) and L.3 ([#1134](https://github.com/hextriclosan/rusty-jvm/pull/1134)) |
| 2 | fields, elements, `new` and casts without the handler | `-Xjit` | `field`: about 8 by functions, about 5 in place, from 168 | 6 | done. 2.1 is merged ([#1181](https://github.com/hextriclosan/rusty-jvm/pull/1181)): `translate/fields.rs`. For `getfield` and `putfield` of a field that the interpreter has found, the code calls `runtime::get_field` or `runtime::put_field` with the place of the operands, the word of the field and what the word holds. The function reads the reference off the frame, and leaves for a null one; the code then leaves at the instruction, and the interpreter throws. The compiler gets what the interpreter has found of the class of a method with the method (`Refs`), and the log counts these instructions as done by a function. A round of a loop that reads a field goes from 338 machine instructions to 116, and one that writes a field from 339 to 111, where the interpreter takes 708 and 701. Of the works, `field` takes 357 for 1,024, which is 0.21 of what it takes interpreted, `new` 3,731 for 4,395 (0.86), `map` 35,330 for 39,185 (0.90) and `string` 42,573 for 45,928 (0.78). 2.2 is merged ([#1182](https://github.com/hextriclosan/rusty-jvm/pull/1182)): `translate/static_fields.rs`. A static field that the interpreter keeps for the class of the method is read and written where it is, by an atomic load and an atomic store of the code generator: the interpreter reads and writes every field that way, and a `volatile` field needs it. It is machine code that calls nothing, where the plan had a function in mind: the place of the word stays for as long as the VM runs. A field of a class that is not initialized when the method is compiled goes by the handler, which initializes the class. A round of a loop that reads a static field goes from 281 machine instructions to 38, and one that writes it from 279 to 36, where the interpreter takes 592 and 587. Of the works, `static` takes 123 for 851 (0.09 of what it takes interpreted), `new` 3,239 for 3,731 (0.75), `string` 38,043 for 42,573 (0.70) and `map` 34,520 for 35,330 (0.88). 2.3 is merged ([#1183](https://github.com/hextriclosan/rusty-jvm/pull/1183)): `translate/arrays.rs`. The eight array loads, the array stores but `aastore`, and `arraylength` call `runtime::get_element`, `runtime::put_element` and `runtime::array_length` with the place of the operands, and the first two with what the instruction loads or stores. The functions have the null check and the check of the index, and the code leaves where one fails. Nothing has to be found for these instructions, so they go by the function under `-Xcomp` as well. A round of a loop that loads an element goes from 322 machine instructions to 158, one that stores an element from 298 to 157, and one that asks for the length from 277 to 108, where the interpreter takes 729, 705 and 645. Of the works, `array` takes 381 for 684 (0.22 of what it takes interpreted), `sort` 1,474,108 for 2,695,580 (0.33) and `virtual` 1,478 for 1,641 (0.65). 2.4 is merged ([#1184](https://github.com/hextriclosan/rusty-jvm/pull/1184)): `translate/objects.rs`. `new` of a class whose layout the interpreter keeps, which it does once the class is initialized, calls `runtime::new_instance` with that layout. The function writes the pc and the depth of the operand stack to the frame first, as a collection for room tells the roots of the frame by them, makes the instance, puts the reference on the operand stack, and has the run forget what is in flight. Where there is no room the code leaves, and the interpreter throws the `OutOfMemoryError`. A round of a loop with `new Object()` goes from 1,772 machine instructions to 1,570, and one with `new Point(i, 1)` from 3,032 to 2,824, where the interpreter takes 1,892 and 3,595: what is left of a `new` is the heap's own work. Of the works, `new` takes 3,035 for 3,241 (0.70 of what it takes interpreted). The fixture of this step showed that a compiled loop collects at each of its rounds while the heap is over its capacity and nothing can be freed, where the interpreter collects at every 4,096th instruction: the next pull request is for that. That change is merged ([#1185](https://github.com/hextriclosan/rusty-jvm/pull/1185)): `runtime::poll` counts a call that is for an overfull heap as the interpreter counts an instruction, and stops a thread that was asked to stop at once (§4.5). The fixture has 13 collections with the compiler on, where it had 17, and 10 interpreted. 2.5 is merged ([#1186](https://github.com/hextriclosan/rusty-jvm/pull/1186)): `checkcast` and `instanceof` in `translate/objects.rs`. They call `runtime::cast` with the class that the interpreter keeps for their constant, which has the answers that the interpreter found, by the class of the object: all of them, and not only the one of the class met last, as the plan had it. Where no answer is kept for the class of an object, and where an object cannot be cast, the code leaves, and the interpreter finds the answer and keeps it, or throws. A round of a loop with a `checkcast` goes from 389 machine instructions to 129, and one with an `instanceof` from 383 to 134, where the interpreter takes 771 and 854. Of the works, `map` takes 32,382 for 33,344 (0.83 of what it takes interpreted). 2.6 is merged, in two parts. The fields are merged ([#1195](https://github.com/hextriclosan/rusty-jvm/pull/1195)): for a `getfield` and a `putfield` of a field that the interpreter has found, the code goes from the reference to the word of the field by itself and reads or writes it there, by `Code::word_of_an_instance`. It is six loads and four checks, where the plan had three loads: the code asks what the heap asks, that the reference is one of an object, that the object is an instance, and that the instance has the word, as no verifier has looked at the class. A chunk of the table of the heap is one pointer for it (`table.rs`), where it was a `OnceLock`. A round of a loop with a `getfield` goes from 118 machine instructions to 64, and one with a `putfield` from 111 to 62. Of the works compiled: `field` takes 201 (was 357, 0.13 of interpreted), `new` 2,164 (was 2,325), `map` 23,119 (was 24,035), `sort` 1,408,027 (was 1,449,679). The elements are merged ([#1196](https://github.com/hextriclosan/rusty-jvm/pull/1196)): the eight array loads, the stores but `aastore`, and `arraylength` go to the array the same way (`Code::element_of_an_array`), and read or write the element where it is, of the size that the instruction takes. Where the array has elements of another size, or an element of two bytes of another sign, than the instruction takes, the code leaves to the interpreter, which goes by the array. A round of a loop with an `iaload` goes from 153 machine instructions to 76, one with an `iastore` from 154 to 73, and one with an `arraylength` from 102 to 62. Of the works compiled: `array` takes 218 (was 370, 0.14 of interpreted), `sort` 903,065 (was 1,408,027, 0.22), `virtual` 960 (was 1,029). With it every step of phase 2 is written. What this phase has to watch for, a method compiled before its fields were found, is taken away by a step that is not of the plan, which is merged ([#1197](https://github.com/hextriclosan/rusty-jvm/pull/1197)): a method is compiled again with what the interpreter found since (§3). An instruction that goes by the handler only for want of a field, a class or a method that was not found has a step of its own, `runtime::step_that_waits`, which counts it for the method. When the code of a method has waited 256 times for each byte of the method, and as often as makes a method hot at the least, the method is looked at again (`policy::count_a_wait`): to compile takes about 90,000 machine instructions for a byte of a method, and a wait about 260 more than the instruction takes in new code, so the waits have then taken about what new code takes to make. If the interpreter found any of what the code waits for, the method is compiled again, two times at the most, and the frame that counted goes on in the new code from its next way in. The code of a method is one pointer for it, where it was a `OnceLock`, and the code that a method had before is kept. A loop that is hot long before it gets to its fields and its call takes 1,225 machine instructions for a late round, where it took 3,094, and 3,934 interpreted. With `-Xjit -Xcomp`, where nothing is found when a method is compiled, `field` takes 235 for 1,016, `static` 154 for 860, `new` 2,221 for 4,033, `call` 781 for 987, `map` 23,143 for 30,971 and `string` 27,773 for 33,461; a start compiles 3 methods again, of 2,228, and takes what it took. With the default threshold no method of the works is compiled again: the hot path of a method has run when the method is compiled. A call of compiled code takes 16 to 22 machine instructions less by the pointer: `call` takes 730 (was 752), `virtual` 944 (was 960), `fib` 1,349,117 (was 1,390,050). A second step that is not of the plan is merged ([#1198](https://github.com/hextriclosan/rusty-jvm/pull/1198)): the verifier of the code generator is left to the builds with debug assertions (`code.rs`, §6). It looked at the intermediate code of every method at several places of a compile, in every build. A method takes 5.8 microseconds an instruction to compile, where it took 8.4: a start under `-Xjit -Xcomp` takes 0.67 s for 0.89 s, and 11,769M machine instructions for 17,760M, and one with a threshold of 2 takes 6,039M for 8,802M. The hot methods of the works take 0.34 ms a method to compile, where they took 0.48, and `sort` takes 800,560 machine instructions a round over its first thousand rounds, with the compiles, where it took 899,757. The other allocator of registers that Cranelift has, of one pass, was measured too, and is not taken: a compile takes half the time with it, but its code is 43% longer, and `loop`, `field` and `array` take 40% to 50% more machine instructions. |
| 3 | a call from compiled code to compiled code | `-Xjit` | set when phase 0 has measured what a call pays | 3 | done. 3.1 is merged ([#1187](https://github.com/hextriclosan/rusty-jvm/pull/1187)): `translate/calls.rs`. For an `invokestatic` and an `invokespecial` of a method that the interpreter keeps for the constant, the code calls `runtime::call_static` or `runtime::call_special`. The function makes the frame as the handler makes it (`ops_reference_processor::call_found`), and calls the code of the method, if it has any and the machine stack has room. When that code has left, the caller goes on if its frame is on top again after the call, and leaves if not. The function of the VM calls the code of the callee, and not the code of the caller, as the plan had it: a call is one call of the VM, and takes 80 bytes of the machine stack and the frame of the code. A native method, a `synchronized` one and a call by a constant that was not read go by the handler. A round of a loop that calls an empty static method goes from 843 machine instructions to 678, and one that calls a method with an argument and a result from 1,047 to 794, where the interpreter takes 929 and 1,212. Of the works compiled for interpreted: `call` 0.54 (was 0.71), `new` 0.61 (0.71), `fib` 0.72 (0.94), `map` 0.77 (0.83), `string` 0.61 (0.68). What a call pays for now is its frame: a call and its return take about 570 machine instructions interpreted, in the VM's own code, and about 650 from code to code, with the return still by the handler. A try came before this step and is not in the plan: the count of a call and of a loop round in line, and the look for a way in in line. It was dropped: in line the count made the loop of the interpreter larger, and a call 1% slower with no compiler, and the look for a way in in line made the calls of compiled code 1.6% slower, for 3% to 6% on code that is never compiled. 3.2 is merged ([#1189](https://github.com/hextriclosan/rusty-jvm/pull/1189)): `invokevirtual` and `invokeinterface` in `translate/calls.rs`, by a constant that the interpreter has read. The code calls `runtime::call_virtual` or `runtime::call_interface`, which takes the method that the interpreter keeps for the class of the object (`MethodRef::of_class`): for every class that the instruction has met, where the plan had two. The call is then made as that of 3.1. On null, on an object of a class that the instruction has not met, and for a native method or a `synchronized` one, the function has the handler make the call (`runtime::step`), and the code leaves only if a frame is on top that it did not make. With the VM built as one unit ([#1188](https://github.com/hextriclosan/rusty-jvm/pull/1188)), a round of a loop with a call on an object goes from 1,252 machine instructions to 1,050, and one with a call by an interface from 1,211 to 991, where the interpreter takes 1,471 and 1,328. Of the works compiled for interpreted: `virtual` 0.58 (was 0.70), `map` 0.75 (0.81). Two changes of what a call pays for its frame came next, and are not steps of the plan: they are the VM's own code, the same for the interpreter and for compiled code. The call of a native method is a function of its own, out of `invoker::invoke` ([#1190](https://github.com/hextriclosan/rusty-jvm/pull/1190)): a call takes about 1% less. And a call makes its frame from the operand stack of the caller ([#1191](https://github.com/hextriclosan/rusty-jvm/pull/1191)): the arguments go into the locals of the new frame with no copy on the way, by `invoker::invoke_from_the_stack`, which the handlers and the code both call, where the code had `call_found`. A round of a loop with a call takes 60 to 120 machine instructions less, interpreted and compiled: of the works, `call` takes 1,465 interpreted (was 1,553) and 803 compiled (was 904), and `fib` 2,003,386 and 1,496,331 (were 2,146,793 and 1,654,001). A third takes the looks that a call has at its method into the call ([#1192](https://github.com/hextriclosan/rusty-jvm/pull/1192)): 62 machine instructions less for a call by the interpreter, and 26 to 45 for a call of compiled code. 3.3 is merged ([#1193](https://github.com/hextriclosan/rusty-jvm/pull/1193)): a return of compiled code calls `runtime::return_`, which has the handler of the returns pop the frame (`Run::return_of_compiled_code`), where it called the step that does any instruction. The handler does all that it did: the value to the frame of the caller, the monitor of a `synchronized` method, the object with a finalizer. A return is not in machine code, as the plan had it: to pop a frame is the VM's own work for as long as a frame is a structure of the VM, so a `synchronized` method needs no way of its own. A round of a loop with a call takes 20 to 29 machine instructions less: `call` takes 749 compiled (was 776, 0.53 of interpreted) and `fib` 1,389,360 (was 1,442,338, 0.74). |
| 4 | values in registers | `-Xjit` | `loop`: under 1 | 2 | in work. 4.1 is merged ([#1199](https://github.com/hextriclosan/rusty-jvm/pull/1199)): what is on the operand stack is in registers inside a block (`Code::held` in `translate/mod.rs`). `Code::put` and its kin keep what an instruction puts in a slot of the operand stack, with its tag, and `Code::value_of` and its kin give it to the instruction that takes it: the instructions are translated as they were, and none of their files names a register. A value of two slots is kept as its 64 bits, and a slot that is moved whole, from a local or by `dup`, as the 64 bits of the slot. `Code::write_back` writes the slots to the frame before a call of the handler, before the functions of the VM for `new`, for a cast and for a call, and where a block ends: at a branch, at a switch, and where the code runs on into the next block. The piece of code that leaves at a check that failed writes them too, and the code beside it goes on with its registers. Of the works compiled: `loop` takes 39 machine instructions a round (was 80, 0.06 of interpreted), `static` 62 (was 113), `array` 126 (was 208), `field` 138 (was 192), `sort` 690,983 (was 800,560, 0.17 of interpreted), `call` 686 (was 722), `virtual` 865 (was 920). A round of a loop with an `iadd` takes 24 machine instructions for 44, one with a `ladd` 37 for 71, one with a `getfield` 50 for 63, and one with an `iaload` 59 for 75. The code of a start under `-Xjit -Xcomp` is 3% shorter, and takes as long to make. A step that is not of the plan is merged ([#1200](https://github.com/hextriclosan/rusty-jvm/pull/1200)): `ldc`, `ldc_w` and `ldc2_w` are machine code (`translate/constants.rs`). They put what the interpreter keeps for their constant once it has loaded it (`ConstantRefs`) on the operand stack: the number, or the reference to the string, the class, the method type or the method handle, which is one object that the VM holds for good. The code has the number or the reference in itself. A constant that was not loaded yet goes by the handler, which keeps it, and counts among what the code of a method waits for (§3). Each such load took a call of the handler: a round of a loop with an `ldc` takes 22 machine instructions for 226, where the interpreter takes 491. A loop with a chain of operations on a `long` and two constants of the pool takes 47 for 524, and one on a `double` with four 71 for 796. Of the works, `sort` takes 635,504 (was 690,983, 0.16 of interpreted): its loop has a constant of the pool. Another step that is not of the plan is merged ([#1201](https://github.com/hextriclosan/rusty-jvm/pull/1201)): a small method inside the code that calls it (`translate/inside.rs`, §4.4). Where the method of an `invokestatic` or of an `invokespecial` is one run of at most 32 bytes of instructions that calls nothing, makes no object and writes at the most once, last, the code of the caller has its instructions in itself, with the arguments of the call as its locals, where they are on the operand stack, and makes no frame. A check that fails inside leaves at the call, and the interpreter makes the call: the exception has the frame of the method. The constructor of `Object` is inside the constructor that calls it, unless a class with a finalizer is loaded. A round of a loop that calls an empty static method takes 23 machine instructions for 537, and one that calls a method with an argument and a result 29 for 617, where the interpreter takes 733 and 970; one that makes an object takes 682 for 1,241. Of the works compiled: `call` takes 63 (was 687, 0.05 of interpreted), `new` 1,492 (was 2,056, 0.40), `map` 19,088 (was 21,709, 0.59), `string` 24,975 (was 26,162, 0.54). A further step that is not of the plan is merged ([#1203](https://github.com/hextriclosan/rusty-jvm/pull/1203)): a small method inside a call on an object (§4.4). Where an `invokevirtual` or an `invokeinterface` has met objects of one class or of two, the code asks the object for its class, and has the instructions of the small method of such a class in itself. For any other object it makes the call as before, and the ways come together after the call. Every check of a call with a method inside leaves by one piece of code. A round of a loop that calls a method on an object by `invokevirtual` takes 89 machine instructions for 781, and one by `invokeinterface` 58 for 761, where the interpreter takes 1,261 and 1,105. Of the works compiled: `virtual`, which calls on objects of two classes by turns, takes 146 (was 861, 0.08 of interpreted), and `map` 16,763 (was 19,128, 0.52). The code of a start with a threshold of 2 is 6% longer, and the start takes 5% more machine instructions: a call on an object has the question, the instructions of the method and the call. A start with the threshold as it is takes what it took. The step after it is open ([#1204](https://github.com/hextriclosan/rusty-jvm/pull/1204)): small methods inside one another (§4.4). A method inside calls a method that is one to have inside itself, by `invokestatic` or by `invokespecial`, and the code has the instructions of that method too: up to four methods inside one another, of 64 bytes of code together, with one write at the most, last. So a constructor has the constructors of its superclasses inside, and the method of the class of a lambda has the method with the body. A round of a loop that calls a lambda takes 54 machine instructions for 772, where the interpreter takes 1,500. Of the works compiled: `map` takes 13,684 (was 16,754, 0.42 of interpreted), `string` 24,338 (was 24,994, 0.52). A loop that makes an object takes what it took, 682 for one with no field and 1,419 for one with two: `new` is a call of the VM, and a constructor that writes two fields is not inside. |
| 5 | the compiler is the default, and this document a description | nothing: `-Xint` turns it off | | 2 | not started |

The aims are estimates: counts of the instructions the code should have. Each phase ends
with the performance tests of §7, and the next one starts from what they printed.

**Why this order.** After phase 1 an instruction in machine code costs about five machine
instructions, and one that goes by the handler costs what it costs today, 150 and more.
Even if one bytecode in twenty goes by the handler, the handlers are then most of the time.
So the heap and the calls come before the registers, which make cheap instructions cheaper.
Phases 2, 3 and 4 do not depend on one another: what the tests print after phase 1 can
change their order.

**Why `-Xjit` first.** Until phase 5 a program that does not ask for the compiler does not
meet it. Each pull request can then be merged when its own tests pass, with nothing to fear
for the programs that run today.

**How the rule grows.** The rule of §2 comes in two strengths, and the plan takes the strong
one first:

| | The frame is right | Values are |
|---|---|---|
| phases 1 to 3 | after every instruction | in the slots, always |
| phase 4 | whenever the VM can look (§2) | in registers between two such places |

**What moves when.** Each phase moves instructions from the handler to machine code:

| Processor of the interpreter | Phase 1 | Later |
|---|---|---|
| constants (0 to 20) | machine code, but `ldc` | |
| loads (21 to 53) | locals in machine code, array elements by the handler | elements in phase 2 |
| stores (54 to 86) | locals in machine code, array elements by the handler | elements in phase 2 |
| stack (87 to 95) | machine code | |
| math (96 to 132) | machine code | |
| conversions (133 to 147) | machine code | |
| comparisons (148 to 166) | machine code | |
| control (167 to 177) | branches and switches in machine code, returns by the handler | returns in phase 3 |
| references (178 to 195) | by the handler | fields, `new`, casts in phase 2, calls in phase 3 |
| extended (196 to 201) | `wide`, `ifnull`, `ifnonnull`, `goto_w` in machine code | |

### The pull requests

The compiler is built by pull requests, each of which goes to `main` by itself and brings
its own tests. The phases below list them, in the order they are merged:

```text
 Phase 0   0.1 ─ 0.2 ─ 0.3 ─ 0.4 ─ 0.5
 Layout    L.1 ─ L.2 ─ L.3                                        beside phases 0 and 1
 Phase 1   1.1 ─ 1.2 ─ 1.3 ─ 1.4 ─ 1.5 ─ 1.6 ─ 1.7 ─ 1.8 ─ 1.9    1.3 to 1.8 in any order
 Phase 2   2.1 ─ 2.2 ─ 2.3 ─ 2.4 ─ 2.5 ─ 2.6                      2.6 needs L.3
 Phase 3   3.1 ─ 3.2 ─ 3.3
 Phase 4   4.1 ─ 4.2
 Phase 5   5.1 ─ 5.2

 30 pull requests, and one for each thing the profile of 0.2 finds
```

Every one of them has the same five things:

| | |
|---|---|
| **one thing** | one mechanism, or one group of instructions. It is small enough to read in one sitting. |
| **unit tests** | in `src/vm/jit/`, beside the code they test. For an instruction: a small method run both ways (§11). |
| **functional tests** | fixtures in the package `samples.jit`, run by `tests/integration_tests_jit.rs` three ways, with the log read (§11) |
| **a green CI** | the suites as they are and the build without the feature, on the pull request. From 1.2 on the four runs of §11 as well, started by hand on its branch: `gh workflow run rust.yml --ref <branch> -f only=compiler`, which starts them and no other job of the night. |
| **numbers** | the table of the performance tests in its description, from 0.1 on |

Four things keep `main` right while the compiler is half built:

| | |
|---|---|
| the compiler is off without `-Xjit`, until 5.1 | a program that does not ask for it runs as it did before |
| whatever has no machine code goes by the handler | the compiler is complete from 1.2 on, and after every pull request that follows |
| the four runs of §11 | a change passes them before it is merged |
| the feature and its door (§5) | the VM builds, and passes its tests, with no compiler in it |

Three kinds of change reach a program that never asks for the compiler, and are merged
with that in mind:

| Change | Pull requests | What it does to every program |
|---|---|---|
| the build | 0.5 | the crates of Cranelift are compiled, and a newer Rust is needed |
| the interpreter's part | 0.3, 0.4, 1.2 | a count at a call and at a backward branch, a note on a frame that a call returned to, and a question for each run. The interpreted column of the performance tests is printed before and after each. |
| the layout track | L.1 to L.3 | all of it: no option turns it off. It is merged as changes of the heap are merged today. |

Three pull requests change nothing that a program can see: 0.3, L.1 and 5.2. A functional
test of their own would have nothing to tell apart, so the suites as they are are their
functional tests, and the lists below say so.

A release made in the middle of the plan has `-Xjit` as an option that is not finished, and
its notes say so.

### Phase 0: foundations

Nothing runs compiled at the end of this phase. Everything the compiler stands on is there.

| Pull request | What it changes | Unit tests | Functional tests |
|---|---|---|---|
| **0.1** Performance tests | `tests/performance.rs`, the fixture of the works, a job of CI. Three of the four ways of §7: this VM interpreted, OpenJDK interpreted, OpenJDK compiled. | the time of a round from two runs; the table as text | each work, with a few rounds, prints on this VM what it prints on OpenJDK, in the ordinary run of the tests. The job of CI prints the table. |
| **0.2** The interpreter, profiled again | What the 143 instructions of a bytecode are, and what a call, a field and an element pay. One pull request for each thing taken out. Compiled code calls these handlers until phases 2 and 3. | of the function each one changes | a fixture on the path each one changes; the interpreted column of the performance tests, before and after |
| **0.3** One instruction as a function | The body of the loop in `Engine::interpret` becomes a function: what it notes before an instruction, its poll, and what it does with an error after it. The loop calls it, and so will `jit/runtime.rs`. | an instruction run on a frame: its result and the pc; one that throws: the frame is at its handler; the poll when its count is up | none of its own. The suites as they are, and the interpreted column of the performance tests. |
| **0.4** The folder, its door, the options | `src/vm/jit/` with `mod.rs`, `policy.rs` and `log.rs`. The options of §3. The counter of a method, added to at a call and at a backward branch. Nothing is compiled yet. | each option, alone and with the others; the counter gets to the threshold by calls, by rounds, by both; nothing is counted without `-Xjit` | a fixture with a method called often and a method with a long loop: `-Xjit -Xlog:jit` names each as hot, once. Without `-Xjit` the log is empty. |
| **0.5** Cranelift in the build | The feature `jit`, the crates, `rust-version`, `jit/code.rs`. The compiler tries itself when it is turned on (§3). CI builds without the feature too. | a function compiled, run, and right; one thread compiles while another runs code; without the feature the door answers no | `-Xjit -Xlog:jit` tells the machine it compiles for, on every platform of CI. A build without the feature says that it has no compiler, and runs the program. |

**Done when:** CI passes on every platform with the feature and without it, the performance
tests print their table in CI, and `-Xjit -Xlog:jit` names the hot methods of a program.

**Done:** all three are so since 0.5 ([#1166](https://github.com/hextriclosan/rusty-jvm/pull/1166)).
The table of §10 has the pull request of each step.

### Phase 1: the compiler, with every value in the frame

```mermaid
flowchart LR
    A["1.1<br/>the blocks<br/>of a method"] --> B["1.2<br/>the first compiler:<br/>all by the handler"]
    B --> C["1.3 to 1.8<br/>machine code,<br/>group by group"]
    C --> D["1.9<br/>the fourth way<br/>of the performance tests"]
    B -. "from here on" .-> CI["CI runs the suites<br/>under -Xjit -Xcomp"]

    classDef ci fill:#dff3e4,stroke:#1e8449,color:#000
    class CI ci
```

| Pull request | What it changes | Unit tests | Functional tests |
|---|---|---|---|
| **1.1** The blocks of a method | `jit/blocks.rs`: the bytecode cut where a branch goes to or comes from, the ways in (§4.1), the depth of the operand stack at every instruction. A method where two ways disagree on the depth is not compiled. The walk of `reference_locals.rs` is shared. | straight code, a branch, a loop, a switch, a handler: their blocks, ways in and depths; two ways that disagree, `jsr`: refused | `-Xjit -Xcomp -Xlog:jit` on a fixture: the log tells the blocks and the ways in of its methods, and refuses none of the JDK's methods that ran |
| **1.2** The first compiler | `jit/translate/`, `jit/runtime.rs`, the fixed layout of a slot. Every instruction is one call of the function of 0.3. A run with the compiler on has a loop that asks for code where a frame is at a way in. It is slow, and it is complete. | a method entered at each of its ways in: the frame after is the interpreter's; a call, a return, a throw: the code leaves, and the right frame is on top; the layout of a slot | `tests/integration_tests_jit.rs` and its first fixtures: a loop, a call, recursion, an exception caught two frames up, a `synchronized` method, a native method. CI gets the four runs of §11. |
| **1.3** Constants, locals, the operand stack | `translate/constants.rs`, `loads.rs`, `stores.rs`, `stack.rs` | each instruction both ways: every constant; a load and a store of each type, in each of the first four locals and beyond; `pop`, `pop2`, `dup` and its five kin, `swap` | a fixture of them; the log says none goes by the handler |
| **1.4** `int` and `long` arithmetic | `translate/math.rs`. The check of a division comes with it: without it the machine would trap. | each instruction both ways, with the least and the largest numbers; the least `int` by -1; a shift by 33; a zero divisor leaves | a fixture; an `ArithmeticException` is caught with its message, and its stack trace has the line it has interpreted |
| **1.5** `float` and `double` arithmetic | `translate/math.rs` | each instruction both ways, with NaN, the infinities and -0.0; `frem` and `drem` | a fixture that prints the bits of every result |
| **1.6** Conversions | `translate/conversions.rs` | each of the fifteen both ways; a number too large for the type, NaN | a fixture |
| **1.7** Comparisons, branches, the poll | `translate/comparisons.rs`, `control.rs`. The poll comes with the branches (§4.5): a loop of machine code with no poll cannot be stopped, and a collection would wait for it for good. | each branch, taken and not; `lcmp`, and the four comparisons of `float` and `double` with NaN; a poll whose flag is set calls the VM | a thread in a compiled loop with no call in it: another thread gets a collection and the stack trace of the first. Under GC stress as well. |
| **1.8** Switches, `iinc`, the extended ones | `translate/control.rs`, `extended.rs` | a `tableswitch` and a `lookupswitch`, at each case and at the default; `iinc`; the `wide` forms; `ifnull`, `ifnonnull`, `goto_w` | a fixture |
| **1.9** The fourth way | The performance tests run this VM with `-Xjit` as well, and assert (§7). The threshold, which starts at 1 000, is set. | the table with four columns | the job of CI: no work is slower compiled than interpreted |

In this phase every instruction does to the slots what the interpreter does, with the
reading of the bytecode and the search for the handler gone:

```text
 iload_3:      x = slot[3]                  ; a local
               stack[0] = x                 ; with the tag of a number
 iload_0:      y = slot[0]
               stack[1] = y
 if_icmpge:    a = stack[0];  b = stack[1]
               if a >= b goto out
 …
```

| One round of the loop of §4.3 | Machine instructions | |
|---|---:|---|
| the interpreter, today | 1 434 | measured |
| phase 1 | about 45 | an estimate: three to five for a bytecode |
| phase 4 | 7 | an estimate: the listing of §4.3 |

Where Java and the machine differ, the code generator must be told:

| | Java | To do | In |
|---|---|---|:---:|
| `idiv`, `ldiv` by zero | `ArithmeticException` | a check that leaves | 1.4 |
| the least `int` by -1 | the least `int`, no error | a check, and the answer by itself | 1.4 |
| a shift by 33 | by 1: the count is taken by its low bits | the same in Cranelift: a test makes sure | 1.4 |
| `frem`, `drem` | as C's `fmod` | the function the interpreter uses, called | 1.5 |
| `f2i` of a number too large, or of NaN | the largest `int`, or 0 | the conversion that saturates | 1.6 |
| `fcmpl`, `fcmpg` with NaN | -1 or 1, by the instruction | two comparisons | 1.7 |

**Done when:** the four runs of §11 pass, and the performance tests show `loop` faster
compiled than interpreted.

**Watch for:** a way in that the loop takes with a frame that is not as the code expects. The
depth of 1.1 is what the code relies on.

### Layout track: an object in one block

**Merged:** L.1 is [#1132](https://github.com/hextriclosan/rusty-jvm/pull/1132), L.2 is
[#1133](https://github.com/hextriclosan/rusty-jvm/pull/1133) and L.3 is
[#1134](https://github.com/hextriclosan/rusty-jvm/pull/1134). An object is one block of
memory, as the last line of the picture below shows, and 2.6 can be done when phase 2 gets
to it. [object_layout.md](object_layout.md) tells what an object is now.

**Measured and not done:** a pool that keeps the blocks of dead objects for the objects to
come, in front of the allocator of the system. After L.3 it took 14% of the instructions off
`new int[8]` and 6% off `new Object()`, but 4% of the cycles off the work `new`, nothing off
`map`, `sort`, `string` and `array`, and it added 5 to 8 MB to the peak of memory. The
allocators of the systems are fast for small blocks. A pool does not end the sizes the
allocator of macOS gives its blocks either ([object_layout.md](object_layout.md) §7): only
blocks the VM carves itself would.

It ran beside phase 0, and phase 2 ends on it. It is worth doing with no compiler at
all: [object_layout.md](object_layout.md) §8 lists it. The interpreter saves a load for
every field, and the heap takes one block of memory for an object and gives one back, where
it takes two. The profile of 0.2 found that an allocation is about 1,300 machine
instructions, of which the two blocks are nearly half; one block less is about 290.

```text
 at 0.7.0     reference ─▶ chunk ─▶ slot ─▶ what it is, and where its words are ─▶ header · field · field

 after L.1    reference ─▶ chunk ─▶ slot ─▶ what describes it, and where its words are ─▶ header · field · field
                                            the object tells what it is, and the slot is a plain pointer

 aimed at     reference ─▶ chunk ─▶ slot ─▶ what describes it · header · field · field       an instance
                                            what describes it · length · elements             an array

              a load fewer to a field, one block of memory an object, and every offset fixed
```

| Pull request | What it changes | Unit tests | Functional tests |
|---|---|---|---|
| **L.1** The slot points at the object | A slot is a plain pointer to the object, and the object tells what it is: what describes it comes first in it, and says first whether it describes an instance or an array. The `HeapValue` is what the heap lends, no longer what it keeps. | what an object is by where it is; an object back from its pointer; a copy as what it is; a reference of a dead object given to one of the other kind | a fixture with instances and arrays side by side, the dead of each kind giving their references to the other, with GC stress and without. The costs of fields, elements and allocation, before and after: nothing a program can see changes. |
| **L.2** An array in one block | what describes it, its length, then its elements, in one block of memory | an array of each type of element: its length, its elements, what it takes; a copy | a fixture with an array of every type; `array` of the performance tests and the cost of `new int[8]`, before and after |
| **L.3** An instance in one block | what describes it, then its header and its fields, in one block of memory | the words of an instance by its layout; what it takes; a copy; a class mirror | a fixture with a field of every kind, read and written, with GC stress and without; `field` and `new` of the performance tests, before and after |

### Phase 2: the heap without the handler

A handler reads its instruction, looks up what the interpreter found once, takes its
operands off the frame, and does the work. Compiled code knows the first three when it is
made.

| Pull request | What it changes | Unit tests | Functional tests |
|---|---|---|---|
| **2.1** Fields | `getfield` and `putfield` of a field the interpreter has found: a function of `runtime.rs`, called with the reference and the word. A null reference leaves. A field not found yet goes by the handler, which finds it. | a field of each kind, read and written both ways; a null reference; a field not found yet | a fixture; the log says its fields go by a function; a `NullPointerException` has the helpful message and the line it has interpreted |
| **2.2** Static fields | read and written at their fixed place, once the class is initialized | both ways; a class not initialized yet goes by the handler | a fixture whose class initializers print: each class is initialized at the moment it is when interpreted |
| **2.3** Array elements, `arraylength` | functions with the null check and the bounds check. `aastore` stays with the handler: it checks the type of what it stores. | an element of each type both ways; the index -1, and the length; a null array | a fixture; an `ArrayIndexOutOfBoundsException` has the message it has interpreted |
| **2.4** `new` | a function that allocates by the layout, for a class that is initialized | both ways; a class not initialized yet goes by the handler | a fixture that allocates in a compiled loop with a small `-Xmx`: it collects, and ends in `OutOfMemoryError` where the interpreter does |
| **2.5** `instanceof`, `checkcast` | the answer for the class the instruction met last is kept | both ways: the class kept, another class, null | a fixture; a `ClassCastException` has the message it has interpreted |
| **2.6** In place | After L.3: a field is three loads in the code, an element the same with a comparison. | the tests of 2.1 and 2.3, on the new code | the log says fields and elements are in machine code; `field`, `array` and `sort` of the performance tests |

**Done when:** the four runs pass, and the performance tests show `field`, `array`, `new` and
`sort` faster.

**Done:** the four runs passed for each step, the last of them 2.6 ([#1196](https://github.com/hextriclosan/rusty-jvm/pull/1196)).
Compiled, by the machine instructions of a laptop, `field` takes 0.13 of what it takes
interpreted, `array` 0.14, `sort` 0.22 and `new` 0.59.

**Watch for:** a method compiled before its fields were found. Its instructions go by the
handler until the method is compiled again (§3). Under a threshold the hot path of a method
has run before the method is compiled, and has found its fields.

### Phase 3: calls without the loop

In phase 1 every call leaves: the loop runs the callee and enters the caller again after it.
In this phase compiled code calls compiled code, as §4.4 tells.

| Pull request | What it changes | Unit tests | Functional tests |
|---|---|---|---|
| **3.1** `invokestatic`, `invokespecial` | The code has `runtime.rs` make the frame of the callee, and calls the code of the callee. Two things come with it, as a call is wrong without them: when the callee leaves, the caller leaves, down to the loop; and the check for room on the machine stack. | caller and callee compiled: the value comes back; the callee leaves: the caller leaves, and the frames are right; no room: the call leaves | fixtures: recursion; an exception thrown three calls down and caught at the top, with the stack trace it has interpreted; a recursion with no end gets its `StackOverflowError`, and the program goes on |
| **3.2** `invokevirtual`, `invokeinterface` | by the two classes the instruction has kept | a receiver of the first class, of the second, of a third; a null receiver leaves | a fixture with three classes of one interface; a call on null has its helpful message |
| **3.3** Returns | in machine code. A `synchronized` method returns by the handler, which releases its monitor. | a return of each type, to code and to the loop | a fixture; `call`, `virtual`, `fib`, `map` and `string` of the performance tests |

Native methods, `synchronized` methods and `invokedynamic` stay with the handler. Lambdas left it
later (§4.7).

**Done when:** the four runs pass, and the performance tests show the five works faster.

**Done:** the four runs passed for each step, the last of them 3.3 ([#1193](https://github.com/hextriclosan/rusty-jvm/pull/1193)).
Compiled, by the machine instructions of a laptop, `call` takes 0.55 of what it takes
interpreted (0.71 before the phase), `virtual` 0.51 (0.70), `fib` 0.76 (0.94), `map` 0.71
(0.83) and `string` 0.60 (0.68).

**Watch for:** what a call pays for the frame itself. That is the VM's own code, the same for
the interpreter, and 0.2 measures it.

**A call by itself.** With the phase done, a call and its return still take about 600 machine
instructions from code to code, all of them the VM's: a function makes the frame and a function
takes it away. A profile of the start of a large program has half of the time there. These steps
take the call out of the VM:

| Step | What it changes | Status |
|---|---|---|
| **3.4** The slots of a thread in one piece | The arguments of a call are the first locals of its frame where they are. A call allocates nothing and copies nothing (`stack/slot_stack.rs`). | merged ([#1240](https://github.com/hextriclosan/rusty-jvm/pull/1240)) |
| **3.5** The frames of a thread in one piece | A frame has a fixed layout, and the newest one is told by one pointer: machine code can make a frame and take it away (`stack/frame_stack.rs`). A run of the interpreter takes no memory of its own. | merged ([#1242](https://github.com/hextriclosan/rusty-jvm/pull/1242)) |
| **3.6** Returns in machine code | The code takes its frame away, and hands the value to the code that called. A frame that holds a monitor returns by the VM (`translate/frames.rs`). | merged, with the two below ([#1243](https://github.com/hextriclosan/rusty-jvm/pull/1243)) |
| **3.7** `invokestatic` and `invokespecial` in machine code | The code makes the frame and calls the code of the method. A method with no code goes by the VM. | merged |
| **3.8** `invokevirtual` and `invokeinterface` in machine code | by the first two classes that the instruction has met. A call on an object of a third class goes by the VM, and its return does not. | merged |

Machine instructions of a call with its return, compiled, in a loop:

| | static, one argument | static, two arguments and a result | on an object of three classes | by an interface |
|---|---|---|---|---|
| before 3.4 | 611 | 665 | 919 | 794 |
| 3.4 | 515 | 571 | 815 | 686 |
| 3.5 | 507 | 558 | 815 | 690 |
| 3.6 to 3.8 | 149 | 172 | 440 | 197 |

### Phase 4: values in registers

Until here the frame is right after every instruction. From here on it is right where the VM
can look, and nowhere else (§2).

| Pull request | What it changes | Unit tests | Functional tests |
|---|---|---|---|
| **4.1** The operand stack in registers | inside a block. What is on it where a block ends, or where the VM can look, is written to the frame. | a value on the stack across the end of a block, across a call of the VM, and when the code leaves: the frame is the interpreter's, tags and all | a fixture with conditional expressions, and calls inside expressions that allocate: a reference that is only on the operand stack lives through a collection. It runs under GC stress. |
| **4.2** Locals in registers | Each way in loads them from the frame. Each place the VM can look writes back those that changed. | a local changed in a loop is in the frame at a poll that finds a request, at a call of the VM, and when the code leaves; a way in at a loop head loads it | a fixture: an object that only a local of a compiled loop holds lives through the collections of another thread, and a stack trace of the loop taken by another thread has its line. Under GC stress as well. `loop` of the performance tests. |

Two things hold from 4.1 on, as a write-back is wrong without them:

- **Tags.** The compiler knows of each value whether it is a reference, and a write-back
  writes the tag with it.
- **Stress.** Under `-XX:+GCStressAtSafepoints` every poll calls the VM (§4.5), so every
  poll writes back and a collection reads what was written.

**Done when:** the four runs pass, and `loop` is under one instruction for a bytecode.

**Watch for:** a value that is not written back. The collector then frees an object the code
still has, or a handler reads an old value. The runs with stress are what finds it.

### The tick of a server

Objective 1 of the project is the time of a tick of a Minecraft server. So from here on a step
is chosen by the profile of a running server, and judged by the time of its tick: 256 chunks
and 300 mobs, warm, on a laptop with macOS. The reference JVM takes 2.1 ms, 6.4 ms with its
first compiler only, and 156 ms interpreted. The time
of one build differs by some 3% from run to run, so the machine instructions of a tick are
counted too: 390 million now. A tick has to take less than 50 ms for a server to
keep up: that is the first aim, and the first compiler of the reference JVM the second.

| Step | A tick | Status |
|---|---|---|
| methods with branches, casts and calls inside their callers (§4.4) | 137 → 93 ms | merged ([#1254](https://github.com/hextriclosan/rusty-jvm/pull/1254)) |
| constructors inside, also with finalizers in the program | 93 → 81 ms | merged ([#1255](https://github.com/hextriclosan/rusty-jvm/pull/1255)) |
| calls on objects of many classes by the code | 81 → 71 ms | merged ([#1256](https://github.com/hextriclosan/rusty-jvm/pull/1256)) |
| compiling again for the classes that calls met later (§3) | 71 → 70 ms, and 5% fewer machine instructions | merged ([#1258](https://github.com/hextriclosan/rusty-jvm/pull/1258)) |
| an object is found once (§4.6) | 70 → 60 ms, and 17% fewer machine instructions | merged ([#1259](https://github.com/hextriclosan/rusty-jvm/pull/1259)) |
| one load from a reference to its object | 60 → 54 ms, and 9% fewer machine instructions | merged ([#1260](https://github.com/hextriclosan/rusty-jvm/pull/1260)) |
| casts and `instanceof` answered by the code (§4.4) | 55 → 53 ms, and 7% fewer machine instructions | merged ([#1261](https://github.com/hextriclosan/rusty-jvm/pull/1261)) |
| `Object.getClass` in machine code (§4.4) | 56 → 50 ms, and 12% fewer machine instructions | merged ([#1262](https://github.com/hextriclosan/rusty-jvm/pull/1262)) |
| calls that cost less (§4.4) | 45 → 42 ms, and 9% fewer machine instructions | merged ([#1266](https://github.com/hextriclosan/rusty-jvm/pull/1266)) |
| frames of methods inside only where one is needed (§4.4): methods inside that make objects, call others or fail after a write | 42 → 36 ms, 4% fewer machine instructions and 11% fewer cycles. 0.55 million calls for 1.52 million | merged ([#1268](https://github.com/hextriclosan/rusty-jvm/pull/1268)) |
| `Thread.currentThread`, identity hash codes and stores of references without the interpreter (§4.4) | 35.2 → 33.5 ms, 7% fewer machine instructions. An operation: 684 → 28, 778 → 49 and 366 → 161 machine instructions | merged ([#1278](https://github.com/hextriclosan/rusty-jvm/pull/1278)) |
| the code of the methods in one piece of memory (§6) | 32.2 → 31.1 ms: the processor takes 4% fewer cycles for an instruction. A start of a small program under `-Xcomp` has its 5.2 MB of machine code in 5.3 MB of memory, where it took 51 MB | merged ([#1288](https://github.com/hextriclosan/rusty-jvm/pull/1288)) |
| lambdas in machine code (§4.7) | 30.9 → 25.3 ms, 12% fewer machine instructions. An object of a lambda: 3,301 → 685 machine instructions | merged ([#1290](https://github.com/hextriclosan/rusty-jvm/pull/1290)) |
| calls on objects of many classes, each with a method of its own (§4.4) | 26.2 → 21.9 ms, 18% fewer machine instructions. A call on objects of twelve classes: 667 → 187 machine instructions | merged ([#1291](https://github.com/hextriclosan/rusty-jvm/pull/1291)) |
| fields that are not `volatile` read and written plainly (§4.6) | 21.3 → 20.2 ms: the processor takes 5% fewer cycles | merged ([#1294](https://github.com/hextriclosan/rusty-jvm/pull/1294)) |
| the class of an object told by where its layout is (§4.4): no load of what describes the object before a call | 20.6 → 20.3 ms, 2% fewer machine instructions | merged ([#1295](https://github.com/hextriclosan/rusty-jvm/pull/1295)) |
| where the next frame goes in a register, and no table of blocks for a call (§4.4) | 21.1 → 19.8 ms: the processor takes 4% fewer cycles | open ([#1296](https://github.com/hextriclosan/rusty-jvm/pull/1296)) |
| objects made with no call of the VM, from the memory and the numbers of dead ones | tried, and left out: 13% fewer machine instructions, and no less time. The objects of the world are then spread over more memory | dropped for now |
| other natives that many calls go to | | next |
| the pauses of the collector shared by some threads ([garbage_collection.md](garbage_collection.md) §1) | 48 → 47 ms. The longest ticks, with a pause in them, 349 → 130 ms | merged ([#1264](https://github.com/hextriclosan/rusty-jvm/pull/1264)) |

Locals in registers (4.2) were tried, and changed nothing for the start of a server. They come
back when the calls are cheaper, by the same measure.

### Phase 5: the default, and this document

**The bar.** Before 5.1 is merged, the four runs pass on every platform, and the performance
tests show no work slower compiled than interpreted, `start` among them: a hello world does
not pay for a compiler it has no use for.

| Pull request | What it changes | Unit tests | Functional tests |
|---|---|---|---|
| **5.1** The switch | Merged ([#1270](https://github.com/hextriclosan/rusty-jvm/pull/1270)). The compiler is on with no option, and `-Xint` turns it off. `-Xjit` is still taken, and changes nothing. CI turns round in the same pull request: the suites run with the compiler by default, and one job runs them with `-Xint`. The interpreter is what compiled code leaves to: it has to stay right by itself. | what `policy.rs` says with no option, with `-Xint`, with `-Xjit` | a fixture run with no option: `-Xlog:jit` tells of compiled methods. With `-Xint` it tells of none. |
| **5.2** The documents | Part II of this document goes, with the two notes that name the parts. Part I tells in the present tense what is there: the listing of §4.3 is what the compiler prints, and §7 has the table the tests print. Why Cranelift, the table of §6, becomes a decision in [design-decisions.md](design-decisions.md). In the README the compiler leaves the roadmap. | none: it has no code | none: it has no code |

**Done when:** a program run with no option runs its hot methods compiled, and this document
has one part.

---

## 11. How it is tested

### The tests of a pull request

**A unit test runs a small method both ways.** Its bytecode is written in the test. The
interpreter runs it on one frame, compiled code on another, and the two frames must be the
same after it: the values, their tags, the pc. The tests are in `src/vm/jit/`, beside the
code they test, and the first of them comes with 1.2.

```mermaid
flowchart LR
    M["a small method<br/>its bytecode written in the test"] --> I["the interpreter"]
    M --> C["compiled code"]
    I --> FI["the frame after"]
    C --> FC["the frame after"]
    FI --> EQ{"the same?<br/>values · tags · pc"}
    FC --> EQ

    classDef now fill:#dff3e4,stroke:#1e8449,color:#000
    classDef new fill:#fde2e2,stroke:#c0392b,color:#000
    class I,FI now
    class C,FC new
```

**A functional test runs a fixture three ways, and reads the log.** The fixtures are Java
programs in the package `samples.jit`, as those of the collector are in `samples.gc`.
`tests/integration_tests_jit.rs` runs each of them three ways and asks two things:

```mermaid
flowchart LR
    F["a fixture<br/>samples.jit.…"] --> A["-Xint"]
    F --> B["-Xjit -Xcomp"]
    F --> T["-Xjit,<br/>a threshold of 2"]
    A --> O{"the same output,<br/>and the same as OpenJDK's?"}
    B --> O
    T --> O
    B --> LG{"-Xlog:jit:<br/>compiled the way<br/>the pull request says?"}
    T --> LG

    classDef now fill:#dff3e4,stroke:#1e8449,color:#000
    classDef new fill:#fde2e2,stroke:#c0392b,color:#000
    class A now
    class B,T new
```

- **The output.** The three ways print the same, and what OpenJDK prints: results, the
  messages of exceptions, the lines of stack traces.
- **The log.** `-Xlog:jit` tells for each method how many of its instructions are in
  machine code, by a function, and by the handler (§3). The test reads that the instructions
  of its pull request went the way the pull request says. Without it a test would pass with
  nothing compiled at all.

### The runs of CI

```mermaid
flowchart TD
    T["the integration suites<br/>as they are"] --> D["no option:<br/>what gets hot is compiled"]
    T --> I["-Xint:<br/>interpreted"]
    T --> X["-Xcomp:<br/>every method compiled<br/>before it has run"]
    T --> N["a threshold of 2:<br/>every method compiled<br/>after it has run"]
    X --> XS["the same,<br/>with GC stress"]
    N --> NS["the same,<br/>with GC stress"]
    P["the performance tests<br/>of §7"] --> PT["a table in the summary<br/>of the run"]

    classDef now fill:#dff3e4,stroke:#1e8449,color:#000
    classDef new fill:#fde2e2,stroke:#c0392b,color:#000
    class T,I now
    class D,X,N,XS,NS,P,PT new
```

- **The same tests, run more ways.** The suites that are there today know nothing of the
  compiler. The options go in by `RUSTY_JVM_TEST_VM_OPTIONS`, as those of the GC stress job
  do. The four red runs of the suites are "the four runs" of §10, and CI has them from 1.2
  on: at night, and when the workflow is started by hand, as it has the GC stress job. They
  are the job `test-with-the-compiler`, four times. Started by hand with `-f only=compiler`,
  the workflow runs the checks of a pull request and these four, and none of its other jobs.
- **On the other systems.** The suites run with no option on each platform, and at night also with
  `-Xcomp` and with a threshold of 2 on Windows and macOS. At night one run has the compiler off
  (`-Xint`): the interpreter does whatever compiled code leaves, and has to be right by itself.
- **The tests of the compiler itself** say how the compiler works for each VM they start.
  Where the options of a run say it for every VM, a test that tells what a threshold does has
  nothing to tell, and leaves.
- **Why two ways.** Under `-Xcomp` nothing was found by the interpreter when a method is
  compiled, so every field and call goes by the handler at first: that run is for the ways
  in and out, and for a method that is compiled again while its frames run (§3). Under a
  threshold of 2 the fields and calls were found, so the code of phases 2 and 3 runs.
- **The build without the feature.** It tells that the door of §5 is the only way in.
- **The performance tests.** After every phase, and in CI. The numbers go in the description
  of the pull request. This document gets them once, in 5.2.

---

## 12. Risks and open questions

| Risk or question | How we find out | If it goes wrong |
|---|---|---|
| Cranelift on Windows, on Linux, on s390x under QEMU | **answered by 0.5**: it generates code that runs on each of them (§9.2) | the feature is off on that platform, and the VM interprets there |
| One thread compiles while others run code | **answered by 0.5**: it does, on each of them (§9.2) | compiling with the world stopped, as a collection runs |
| The interpreter gets slower by its part of the compiler: the count, the question before an instruction | the interpreted column of the performance tests, before and after 0.3, 0.4 and 1.2. **Measured in 1.2**: nothing for the count, about five machine instructions of a call for the note of a way in, and no question before an instruction: a run asks once. | both go behind one test of whether the compiler is on |
| The layout of the interpreter loop by rustc changes with code the loop does not run: a round of the same empty loop took 424, 425, 427 and 430 machine instructions in four builds of 1.2, where it took 421 before, and 432 in 1.1 with the handler of `ldc` in the loop | the costs of the instructions, counted before and after each pull request | a function that got into the loop is kept out of it (`#[inline(never)]`), as `load_constant` is. Since 1.8 the loop is a function of its own that gets what it needs of the thread from its caller: the look at the thread's own state, whose place rustc changed from build to build, is out of it. 1.3 found what the loop has too little room for: the address of the level of the log, which the `trace!` of each handler asks. With the trace events left out of a release build (#1170) the question is gone, and 17% of the instructions of a simple bytecode with it. |
| The handlers are most of the time after phase 1 | the performance tests of 1.9 | that is expected: phases 2 and 3 are for it, and 0.2 before them |
| A write-back is missing | the runs with GC stress, from phase 4 | |
| A pause while a method is compiled on the thread that runs it | the times of `-Xlog:jit`. In 1.2 a method takes 8 microseconds an instruction: 0.1 s for the largest of a start, of 11,000 instructions. | a compiler thread (§8) |
| A test under `-Xcomp` on a debug build takes 30 s where it takes 2: Cranelift is fifteen times as slow there | the time of the coverage job, which is the one that runs that build | the crates of Cranelift are built with optimizations in a debug build |
| The compiler slows the start of a small program | `start` of the performance tests | the bar of phase 5 is not met, and `-Xjit` stays an option |
| The big-endian job takes twenty times as long under emulation, and more with `-Xcomp` | the first run of it | a part of the suite under `-Xcomp` there |
| The four runs are not in the checks of a pull request: they run at night and by hand, as the GC stress job does | a mistake that gets to `main` shows the next night | the run under `-Xjit -Xcomp` goes to the checks of a pull request |
| Times measured in CI are noisy | the first runs of the job | the assertion gets a margin, or counts instructions where it can |
| The build: 40 more crates, half a minute, a newer Rust | measured (§9.2) | the feature `jit` can be left out of a build |
