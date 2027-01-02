# Management and monitoring

A program asks the VM about itself by the beans of `java.lang.management` and
`com.sun.management`, and a tool as JConsole asks the same from outside, by JMX.

## 1. Watch a program with JConsole

JConsole is a part of the JDK. On Linux and macOS it finds the program by itself: start JConsole, and
choose the program in the list of the local processes:

<img src="images/jconsole-local.png" alt="The dialog New Connection of JConsole, with a program on rusty-jvm in the list of the local processes" width="423">

Or give it the number of the process:

```sh
"$JAVA_HOME/bin/jconsole" <pid>
```

For a program on another machine, or on Windows, start the program with the options of the agent:

```sh
rusty-jvm -Dcom.sun.management.jmxremote.port=9010 \
          -Dcom.sun.management.jmxremote.host=127.0.0.1 \
          -Djava.rmi.server.hostname=127.0.0.1 \
          -Dcom.sun.management.jmxremote.authenticate=false \
          -Dcom.sun.management.jmxremote.ssl=false Main
```

Then connect to it by its address:

```sh
"$JAVA_HOME/bin/jconsole" 127.0.0.1:9010
```

JConsole first tries a connection with encryption, to a local program too. As the program has none,
choose *Insecure connection*.

> With no password and no encryption, whoever gets to the port can control the program. Keep it on
> this machine, as the option for the host above does. To let others in, use the options of the JDK
> for passwords and for SSL.

![The Overview tab of JConsole with the heap, the threads, the classes and the CPU usage of a program on rusty-jvm](images/jconsole-overview.png)

The heap goes up as the program makes objects, and down at each collection. The tab *Memory* tells how
many collections there were and how long they took, and *Perform GC* starts one. *Chart* also has the
machine code of the compiler, as the memory pool `CodeCache`:

![The Memory tab of JConsole with the heap of a program, which goes down at each collection, and 17 collections in 0.092 seconds](images/jconsole-memory.png)

The tab *Threads* has the stack of each thread, the lock that it waits for and who owns it. *Detect
Deadlock* finds the threads that wait for one another:

![The Threads tab of JConsole with two threads in a deadlock, and the stack and the locks of one of them](images/jconsole-threads.png)

The tab *VM Summary* has the VM with its compiler and its collector, the options of the program, and
the machine:

![The VM Summary tab of JConsole: rusty-jvm version 0.7.0 with the rusty-jvm Cranelift Compiler and the collector Mark Sweep](images/jconsole-summary.png)

The tab *MBeans* has every bean with what it tells and what it can do. `dumpHeap` of
`com.sun.management.HotSpotDiagnostic` writes the heap to a file (§2). Its two values are the name of
the file, which ends in `.hprof` and is in the directory of the program if it has no other, and whether
only the objects that are in use are written:

![The MBeans tab of JConsole after dumpHeap wrote the heap to the file heap.hprof, with the commands of DiagnosticCommand in the tree](images/jconsole-mbeans.png)

## 2. Ask a program with `jcmd`, `jstack` and `jmap`

On Linux and macOS the tools of the JDK attach to a program on `rusty-jvm`:

```sh
"$JAVA_HOME/bin/jps" -l               # the programs that run, with their numbers
"$JAVA_HOME/bin/jstack" <pid>         # every thread, its stack and its locks, and deadlocks
"$JAVA_HOME/bin/jmap" -histo <pid>    # how many objects of each class there are
"$JAVA_HOME/bin/jmap" -dump:live,file=heap.hprof <pid>
"$JAVA_HOME/bin/jinfo" <pid>          # the system properties
"$JAVA_HOME/bin/jcmd" <pid> help      # what else can be asked
kill -3 <pid>                         # the threads, on the standard output of the program
```

| Command of `jcmd` | What it does |
|---|---|
| `Thread.print` | the same as `jstack` |
| `GC.class_histogram`, `GC.heap_dump` | the same as `jmap` |
| `GC.run`, `GC.heap_info` | collects the garbage, tells how full the heap is |
| `VM.version`, `VM.uptime`, `VM.command_line`, `VM.flags`, `VM.system_properties` | tells of the VM and its start |
| `ManagementAgent.start_local`, `start`, `stop`, `status` | starts and stops the agent that JConsole talks to |

```mermaid
sequenceDiagram
    participant T as jcmd
    participant D as the dispatcher of SIGQUIT
    participant L as the thread "Attach Listener"
    Note over T: reads hsperfdata_user/pid:<br/>the VM can be attached to
    T->>D: .attach_pid, and SIGQUIT
    D->>L: starts it, with the socket .java_pid
    T->>L: a command, by the socket
    L-->>T: 0 or -1, and the text
```

A dump of the heap is a file of the format HPROF, which Eclipse MAT, VisualVM and other tools read.
It has every object with its fields, every class with its static fields, the stacks of the threads
and the roots. The world is stopped while the file is written. A program dumps its heap by
`HotSpotDiagnosticMXBean.dumpHeap`, on Windows too. The code is in `vm/gc/heap_dump.rs`.

JConsole has the commands in the tab *MBeans*, in `com.sun.management.DiagnosticCommand`. It runs those
that take no options, as `gcHeapInfo` and `gcRun`. The button of any other is gray, as JConsole cannot
hand over a list of options: use `jcmd` for these.

The files are in the directory of the system for temporary files. Only the user of the process and
`root` can ask. All threads of Java have the signal blocked, so it interrupts nothing that they
wait for: one thread of the VM takes it. With no file `.attach_pid` the signal asks for the dump of the
threads. `-Xrs` leaves the signal to the system, which ends the process, and
`-XX:+DisableAttachMechanism` lets no tool attach. The code is in `vm/attach/`.

## 3. How JConsole gets its answers

```mermaid
flowchart LR
    T["JConsole"] -- "remote calls (RMI),<br/>by Java serialization" --> A
    subgraph VM["the program on rusty-jvm"]
        direction LR
        A["the agent of the JDK"] --> S["the MBeanServer"]
        P["the program"] --> S
        S --> B["the beans of the JDK"]
        B --> N["the natives of the VM<br/>system_native/management/"]
    end

    classDef jdk fill:#e8eaf6,stroke:#3949ab,color:#000
    classDef vm fill:#dff3e4,stroke:#1e8449,color:#000
    class A,S,B jdk
    class N vm
```

The agent, the server and the beans are Java code of the JDK. JConsole asks for the agent when it
attaches. The VM also starts it before `main`, if the command line has a system property that starts with `com.sun.management`
(`management::runtime::start_the_agent`), and it has the natives that the beans ask.

## 4. What each bean tells

| Bean | What it tells here | Where |
|---|---|---|
| `RuntimeMXBean` | the process, the options of the VM, when it started, its properties | `management/runtime.rs` |
| `ClassLoadingMXBean` | how many classes are loaded. None is ever unloaded. | `management/runtime.rs` |
| `CompilationMXBean` | the just-in-time compiler and how long it worked. With `-Xint` there is no such bean. | `management/runtime.rs`, `jit/totals.rs` |
| `MemoryMXBean`, `MemoryPoolMXBean`, `GarbageCollectorMXBean` | the heap as one pool, `Heap`, and its one collector, `Mark Sweep` ([garbage_collection.md](garbage_collection.md) §8). The machine code as the pool `CodeCache`, outside the heap. | `management/memory.rs` |
| `ThreadMXBean` | the threads, their states, stacks, locks and CPU time, and deadlocks ([threading.md](threading.md) §11) | `management/threads.rs` |
| `OperatingSystemMXBean` | the memory, the load and the processors of the machine, and what the process takes of them | `management/operating_system.rs` |
| `HotSpotDiagnosticMXBean` | the dump of the heap, and three options: `InitialHeapSize`, `MaxHeapSize`, `ThreadStackSize` | `management/diagnostics.rs`, `management/options.rs` |
| `DiagnosticCommandMBean` | the commands of `jcmd` (§2), but for the dump of the heap and those of the agent | `management/diagnostics.rs`, `attach/commands.rs` |

The pool `CodeCache` has as *used* the bytes of the machine code, and as *committed* the whole pages
that they are on. It is all that is told of the memory outside the heap.

The beans of the logging, of the buffers and those that a program registers need nothing of the VM.

The counts that cost something are made only if somebody asks. How long a thread was blocked is
measured after `setThreadContentionMonitoringEnabled(true)`. The stack of a thread is read with the
world stopped for as long as it takes to copy where its frames are.

## 5. What is not there yet

- **Tools that attach on Windows.** They start code inside of the process, which calls a function of
  the library of HotSpot.
- **Agents that a tool loads,** in Java or as a library.
- **A dump of the heap when it is full** (`-XX:+HeapDumpOnOutOfMemoryError`), and one that is
  compressed.
- **What each thread allocates.**
- **The memory outside the heap** that is not machine code, such as that of the classes.
- **Thresholds of the memory, and notifications** of them and of collections.
