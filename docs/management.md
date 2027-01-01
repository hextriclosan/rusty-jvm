# Management and monitoring

A program asks the VM about itself by the beans of `java.lang.management` and
`com.sun.management`, and a tool as JConsole asks the same from outside, by JMX.

## 1. Watch a program with JConsole

JConsole is a part of the JDK. Start the program with the options of the agent:

```sh
rusty-jvm -Dcom.sun.management.jmxremote.port=9010 \
          -Dcom.sun.management.jmxremote.host=127.0.0.1 \
          -Djava.rmi.server.hostname=127.0.0.1 \
          -Dcom.sun.management.jmxremote.authenticate=false \
          -Dcom.sun.management.jmxremote.ssl=false Main
```

Then connect to it by its address. A program on `rusty-jvm` is not in the list of the local
processes that JConsole shows.

```sh
"$JAVA_HOME/bin/jconsole" 127.0.0.1:9010
```

JConsole first tries a connection with encryption. As this program has none, choose *Insecure
connection*.

> With no password and no encryption, whoever gets to the port can control the program. Keep it on
> this machine, as the option for the host above does. To let others in, use the options of the JDK
> for passwords and for SSL.

![The Overview tab of JConsole with the heap, the threads, the classes and the CPU usage of a program on rusty-jvm](images/jconsole-overview.png)

The heap goes up as the program makes objects, and down at each collection. *Perform GC* in the
tab *Memory* starts one.

The tab *Threads* has the stack of each thread, the lock that it waits for and who owns it. *Detect
Deadlock* finds the threads that wait for one another:

![The Threads tab of JConsole with two threads in a deadlock, and the stack and the locks of one of them](images/jconsole-threads.png)

## 2. How the tool gets its answers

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

The agent, the server and the beans are Java code of the JDK. The VM starts the agent before `main`,
if the command line has a system property that starts with `com.sun.management`
(`management::runtime::start_the_agent`), and it has the natives that the beans ask.

## 3. What each bean tells

| Bean | What it tells here | Where |
|---|---|---|
| `RuntimeMXBean` | the process, the options of the VM, when it started, its properties | `management/runtime.rs` |
| `ClassLoadingMXBean` | how many classes are loaded. None is ever unloaded. | `management/runtime.rs` |
| `CompilationMXBean` | the just-in-time compiler and how long it worked. With `-Xint` there is no such bean. | `management/runtime.rs`, `jit/totals.rs` |
| `MemoryMXBean`, `MemoryPoolMXBean`, `GarbageCollectorMXBean` | the heap as one pool, `Heap`, and its one collector, `Mark Sweep` ([garbage_collection.md](garbage_collection.md) §8). The machine code as the pool `CodeCache`, outside the heap. | `management/memory.rs` |
| `ThreadMXBean` | the threads, their states, stacks, locks and CPU time, and deadlocks ([threading.md](threading.md) §11) | `management/threads.rs` |
| `OperatingSystemMXBean` | the memory, the load and the processors of the machine, and what the process takes of them | `management/operating_system.rs` |
| `HotSpotDiagnosticMXBean` | three options: `InitialHeapSize`, `MaxHeapSize`, `ThreadStackSize` | `management/options.rs` |

The pool `CodeCache` has as *used* the bytes of the machine code, and as *committed* the whole pages
that the code generator took for them. It is all that is told of the memory outside the heap.

The beans of the logging, of the buffers and those that a program registers need nothing of the VM.

The counts that cost something are made only if somebody asks. How long a thread was blocked is
measured after `setThreadContentionMonitoringEnabled(true)`. The stack of a thread is read with the
world stopped for as long as it takes to copy where its frames are.

## 4. What is not there yet

- **The list of local processes of JConsole, and `jcmd`, `jstack` and `jmap`.** They attach to a
  process by a way of HotSpot that the VM does not have.
- **Heap dumps,** and the commands of `DiagnosticCommandMBean`.
- **What each thread allocates.**
- **The memory outside the heap** that is not machine code, such as that of the classes.
- **Thresholds of the memory, and notifications** of them and of collections.
- **Remote calls on Windows,** where the VM has no sockets.
