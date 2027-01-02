# Unreleased

## What's Changed
* A call of compiled code no longer waits for what the call before it wrote: a tick of a Minecraft server takes 19.8 ms, where it took 21.1 ms
* Compiled code tells the class of an object by the first word of the object alone, where it read two more: a tick of a Minecraft server takes 2% fewer machine instructions
* Compiled code reads and writes a field as a `volatile` one only if it is one: a tick of a Minecraft server takes 20.2 ms on an ARM processor, where it took 21.3 ms
* Compiled code calls a method on objects of many classes by itself, whatever method each has: a call takes 187 machine instructions, where it took 667. A tick of a Minecraft server takes 21.9 ms, where it took 26.2 ms
* The machine code of the methods is in one piece of memory, where each method had pages of its own. 5.2 MB of code take 5.3 MB of memory, where they took 51 MB, and a tick of a Minecraft server takes 31.1 ms, where it took 32.2 ms
* A lambda costs what the object of it costs: one that captures something takes 690 machine instructions in compiled code, where it took 3,300, and one that captures nothing is a constant. A tick of a Minecraft server takes 25.3 ms, where it took 30.9 ms, and its start 23 s, where it took 24 s
* On Windows a `FileChannel` locks a file, writes at a place, forces what was written to the device, and its stream tells how much is left to read
* Sockets work on Windows: `Socket`, `ServerSocket`, channels, `Selector` and `Pipe`, and with them the HTTP client and server of the JDK, remote calls, and JConsole by an address
* A Unix domain socket throws an `UnsupportedOperationException`. It failed with an `UnsatisfiedLinkError`
* The heap can be dumped to a file that Eclipse MAT and VisualVM read, and its objects counted by class: by `HotSpotDiagnosticMXBean.dumpHeap`, and on Linux and macOS by `jmap` and `jcmd`. JConsole has the commands of `jcmd` among its MBeans
* JConsole lists a program on Linux and macOS among the local processes, and connects to it with no options. `jstack`, `jinfo`, `jps` and 13 commands of `jcmd` work with it too, and `kill -3` writes what each thread does
* `Thread.getAllStackTraces` gives the stack of every thread. It failed with an `UnsatisfiedLinkError`
* `java.io.tmpdir` is `/tmp` on Linux, whatever `TMPDIR` says, as with HotSpot
* A program and JConsole can ask for the just-in-time compiler: how long it worked, by `CompilationMXBean`, and how much memory its machine code takes, by the memory pool `CodeCache`
* `java.net.http.HttpClient` works on Linux and macOS, and so does `javac` by `javax.tools`: a class of a module of the JDK has the class loader of its module, also if the VM found it itself
* A `FileChannel` reads into and writes from many buffers at once
* A class in the unnamed package can be called `B`, `C`, `D`, `F`, `I`, `J`, `S`, `V` or `Z`, as an obfuscator calls it. The VM took such a name for a primitive type
* Compiled code answers `Thread.currentThread` and the identity hash code of an object by itself, in 28 and 49 machine instructions, where they took 684 and 778. A store of an object in an array takes 161, where it took 366
* `Files.move` and `Files.copy` from one path to another work on Windows
* A ZIP file can be written as a file system. `Deflater` and `Inflater` are whole: they can be reset, take direct buffers, other levels and dictionaries, and give their checksums. They compress to the same bytes as those of the JDK, and a stream that is wrong throws a `DataFormatException`
* The just-in-time compiler is on by default: a method that gets hot is compiled to machine code. `-Xint` turns it off
* Sockets work on JDK 27, which makes a socket wait or not by a method with another signature
* With `-Xjit`, compiled code has methods inside that make objects, call other methods, or can fail after they wrote something: it makes their frames only where one is needed. A tick of a Minecraft server makes a third of the calls that it made, and takes 36 ms, where it took 42 ms
* With `-Xjit`, a call of compiled code by compiled code takes half the machine instructions: about 75 with its return, where it took about 140
* Some threads collect the garbage of a large heap together: a collection of a Minecraft server stops it for 70 ms, where it took 270 ms. `-XX:ParallelGCThreads` sets how many they are
* With `-Xjit`, `Object.getClass` is two loads in compiled code: 32 machine instructions, where it took 1,549. `EnumMap.get` takes 173, where it took 2,112. The average tick of a Minecraft server with 256 chunks and 300 mobs takes less than the 50 ms that it has
* With `-Xjit`, a cast and an `instanceof` are answered in compiled code: a cast takes 40 machine instructions, where it took 116, and a tick of a Minecraft server 7% fewer
* The table of the objects is one piece of addresses, so one load leads from a reference to its object. With `-Xjit` a tick of a Minecraft server takes 9% less time, and its start 6%. The VM reserves 32 GB of addresses for it, which take no memory: a limit of the addresses of a process (`ulimit -v`) must leave room for them
* With `-Xjit`, compiled code finds an object once for all the fields of it that it reads and writes. A tick of a Minecraft server with 300 mobs takes 60 ms, where it took 70 ms
* With `-Xjit`, a method is compiled again when its calls have met objects of other classes for long. Its first code asked the VM to make those calls for good. Such a call takes 74 machine instructions, where it took 1,041
* A thread that was joined is not among the live threads that `ThreadMXBean` tells of. It could be for a moment
* With `-Xjit`, compiled code makes a call on objects of many classes by itself, as `Enum.ordinal`: it takes 145 machine instructions for 493
* With `-Xjit`, a program that loads a class with a finalizer makes its other objects as fast as before: their constructors stay inside the code that calls them
* With `-Xjit`, compiled code has many more of the small methods inside that it calls: those with branches, casts, calls on objects and rare ways that throw. A tick of a Minecraft server with 300 mobs takes 93 ms, where it took 137 ms. `-XX:-Inline` turns it off
* A call of a method handle and of a linked `invokedynamic` takes its arguments with no memory of its own: to make a lambda that captures a value takes a third fewer machine instructions
* A method handle reads and writes a field by its place, with no name looked up: `equals`, `hashCode` and `toString` of a record take half the machine instructions
* With `-Xjit`, `Math.sqrt`, `floor`, `ceil` and `rint`, and the methods that give the bits of a number as `Double.doubleToRawLongBits`, are machine code in place of a call: the start of a Minecraft server takes 11% fewer machine instructions
* A native method of the VM's own is called as a Rust function, with no `libffi` between: `AtomicInteger.incrementAndGet` takes 28% fewer machine instructions with `-Xjit`
* An access through a `VarHandle` that is written with the types of the handle runs in a frame like any other call: the start of a Minecraft server with `-Xjit` takes a fifth less time
* The VM finds its classes, methods and fields faster, by a hash function that is made for speed: the start of a Minecraft server takes 4% fewer machine instructions with `-Xjit`
* The identity hash code of an object is above zero, as with HotSpot. Half of them were below, and a program that took the remainder for a place in an array failed
* A tool as JConsole connects to a program over JMX: with `-Dcom.sun.management.jmxremote.port=<port>` and the options beside it, the VM starts the agent of the JDK. Java serialization works, and remote calls (RMI) with it
* With `-Xjit`, compiled code calls compiled code with nothing of the VM in between: a call with its return takes about 150 machine instructions, where it took 600. A call on an object does so for the first two classes that it has met
* A call of a method is about 100 machine instructions cheaper, interpreted and compiled: the frames of a thread are in one piece of memory, and so are their slots, and the arguments of a call are not copied
* A class that a class of a program names is found by the class loader of that class, where the VM always asked the system class loader. A launcher in a JAR that loads its program with a class loader of its own works: `-jar server.jar` starts a Minecraft server. A class loader finds no class that only another loader has, `Class.getModule` gives the unnamed module of the loader, and a class of arrays has the loader of its elements
* `ProcessBuilder` and `Runtime.exec` start other programs on Linux and macOS, and `ProcessHandle` tells of the processes of the machine, waits for one and ends one. `available()` of a pipe or a terminal gives what is there to read, where it threw an `IOException`. `Thread.setName` gives the thread of the system the name
* `ThreadMXBean` tells of the threads: how many there are, the state, the stack and the locks of each one, how often it was blocked and waited, the time it had a processor, and which threads are in a deadlock. `HotSpotDiagnosticMXBean.getVMOption` gives the sizes of the heap and of a stack. The first thread after `main` has an id of its own, where it had that of `main`
* `java.lang.management` tells of the runtime, the classes, the heap and its collector, and the operating system, and the platform `MBeanServer` works. The VM did not have the library of the package, and a Minecraft server logged an error. `ProcessHandle.current()` gives the process
* The main thread is alive for `Thread.isAlive`, another thread can join it, and it ends when `main` does. An exception that ends `main` is told of at once and not after the last thread ended, and with no empty line after it
* `Thread.getStackTrace` gives the stack of a thread that waits, sleeps or is blocked, and at once. It was empty, and took two seconds. A thread in `LockSupport.park` is `WAITING` or `TIMED_WAITING`, where it was `RUNNABLE`
* `Files.copy` copies a file, a directory and a link on Linux and macOS, with the attributes if the program asks for them. A program reads and changes the permissions, the owner, the group, the times and the user-defined attributes of a file, `Files.probeContentType` gives the type of a file on macOS, and a directory stream is a `SecureDirectoryStream`. `creationTime()` is the time when the file was made. The VM had no natives for them
* `Files.getFileStore` and `FileSystem.getFileStores` give the file systems of the machine, with their names, types and space. The VM had no natives for them, and a Minecraft server asks for the space that is left. `fileKey()` of a file on Linux and macOS has the number of its device, where it was 0 always
* `Class.isHidden` is true for a hidden class, `MethodHandles.classData` gives its data, and `Lookup.defineHiddenClass` initializes it if the program asks for that. A class of `Lookup.defineClass` keeps its name, where it got the name of a hidden class, and a second one of that name is a `LinkageError`
* An instruction loads a dynamic constant: a constant that a bootstrap method computes at its first load, of a primitive type or an object. The VM ended with an error there, also for a `switch` that has a constant of an enum beside its patterns. An `invokedynamic` takes a `long`, a `double` and a dynamic constant as a static argument
* `Class.getNestMembers` gives the members of a nest, for which the VM had no native. The host of a nest comes from the class file, where the VM took it from the name of the class, and a hidden class is in the nest of the class that defined it if the program asks for it
* `Class.forName` calls the `loadClass` of the class of the loader, where it called that of `java.lang.ClassLoader` always, and throws what the loader threw, where it threw a new `ClassNotFoundException`
* `Class.getModifiers` of a class of arrays gives the access of the class of its elements: a class of arrays of a private class is private. It was public always
* `accessFlags()` of a class, a field, a method, a constructor and a parameter gives their flags. The VM had no native for the version of a class file, which tells the JDK what the flags mean. A Minecraft server asks for them when it makes its world
* `Class.getRecordComponents` gives the components of a record, with their types, accessors and annotations. The VM had no native for it, so a library that reads or makes records by reflection, as Gson does, failed
* `Method.getParameterAnnotations` and `Parameter.getAnnotation` give the annotations of the parameters of a method and of a constructor, and `getParameters` gives the names and the flags that `javac -parameters` writes. The VM gave no annotations, so a library that is configured by them, as Log4j is, failed
* `java.util.zip.Adler32`, and `CRC32` of a byte and of a direct buffer, so that a `GZIPInputStream` reads its header
* The system properties are those of the reference JVM: `os.name` and `os.version` as the JDK writes them (`Mac OS X`, `Windows 11`, the release of the kernel on Linux), `java.library.path` with the directories of the system, `sun.java.command`, `java.vm.name` and the others of the VM, and no value for a proxy that nobody named. The VM had `http.proxyHost_VALUE` there, so a program looked for a proxy of that name
* `Selector` waits for many channels in one thread, on Linux and macOS, and `Pipe` makes a pipe. The VM had no natives for them
* `SocketChannel`, `ServerSocketChannel`, `Socket` and `ServerSocket` connect, listen, read and write on Linux and macOS, with their options and limits of time, and as channels that do not wait. The VM had no natives for them
* `Files.move`, `Files.createLink`, `Files.createSymbolicLink` and `Files.readSymbolicLink` give a file another name, one more name and a symbolic link, and tell what a link names, on Linux and macOS. The VM had no natives for them
* `Files.newDirectoryStream`, `Files.list` and `Files.walk` give the entries of a directory on Linux and macOS. The VM had no natives for them
* A file channel writes at a given position, has the system write the file to the device, locks the file or a part of it, and tells how much of the file is left to read: `FileChannel.write(buffer, position)`, `force`, `lock` and `tryLock`, and `available` of the stream of `Files.newInputStream`, on Linux and macOS. The VM had no natives for them
* A class runs the default method of the most specific of its interfaces, wherever it names that interface. A class that named an interface with only the declaration of the method first, and the interface with the default after it, got the declaration: the call ended its thread with an error (`Code context is missing`)
* A class has the static fields of the interfaces that it implements: a read that names the class finds the field of its interface, of an interface above that one, or of an interface of a class above it. The VM ended with an error there (`No field ... found in class hierarchy`)
* A method handle constant of every kind is made: `getStatic`, `putField`, `putStatic` and `invokeSpecial` beside those that were there. A class file of Java 8 has `invokeSpecial` for a reference to a private method (`this::add`): the VM ended with an error there.
* `Lookup.unreflectGetter`, `unreflectSetter` and `unreflectVarHandle` make a handle of a reflected field. The VM ended with a panic there.
* `InetAddress.getLocalHost`, `InetAddress.getByName` and `getAllByName` find a host by its name: the VM asks the system for the name of this host and for the addresses of a host. It had no natives for that.
* `java.lang.StackWalker` walks the stack: `walk` gives the frames of the thread with their classes, methods, descriptors and lines, and `getCallerClass` the class of the caller. The VM had no natives for it.
* `System.getenv` gives the environment of the process: one variable by its name, and all of them as a map. The VM had no native for it.
* A call of a native method that no library has a function for throws `UnsatisfiedLinkError`, with the method in its message as the reference JVM has it, and the program can catch it. The VM ended with an error there.
* `invokespecial` on null throws `NullPointerException` at the call. A class file of Java 10 or older calls a private method by that instruction: the method ran with `this` as null, so a method that does not look at its object returned, and one that does threw from inside itself, with another message and a frame more in its stack trace
* A call of a Java method takes 60 to 120 machine instructions less, of about 550: its arguments go from the operand stack of the caller into the locals of the new frame with no copy on the way. A program that calls much takes 4% to 7% fewer machine instructions
* The interpreter takes 3% to 9% fewer machine instructions for the same program: a release build makes the VM as one unit of generated code, and its file is a seventh smaller
* A thread that comes back from a sleep, from a wait on a monitor, from a lock or from native code while another thread collects the heap again and again goes on after one collection. It was held back for as long as the other thread started its next collection first: ten naps of a millisecond took 25 s on a fast machine, and two hundred take 0.4 s. A thread that waits to collect has its turn the same way
* `Float.intBitsToFloat`, and with it `Math.nextUp`, `Math.ulp` and `Math.scalb` of a `float`, `Random.nextFloat`, `DataInputStream.readFloat` and `ByteBuffer.getFloat`: each of them stopped the VM
* A call through a method handle is four to five times as fast, and joining strings with `+` takes about a third less time
* A method called by reflection or by a method handle runs what the class of the object has for it. `Method.invoke` could run the method of the superclass in place of the one that overrides it, and failed on an abstract method; a handle of a method of an interface stopped the VM
* `MethodHandles.Lookup.unreflect` of a method that is not static
* A call by reflection that is made before the program uses a lambda or joins strings with `+` takes its arguments as Java does. A `Byte` given for a `long` or an `Integer` given for a `double` passed a wrong value, and a wrong argument, a wrong number of arguments or an object of another class was not refused with an `IllegalArgumentException`. Such a call also takes about a quarter less time
* A call by reflection that is made before the program uses a lambda or joins strings with `+` initializes the class of the method, and wraps what the method throws in an `InvocationTargetException`. The static initializer did not run for such a call, and the exception of the method came out as it was
* A stack trace element tells the module of its class, the version of the module and the name of the class loader. A line of a stack trace of a class of the JDK starts with the module: `at java.base/java.lang.String.substring(String.java:2917)`
* A stack trace has no frames of the classes that the JDK makes for lambdas and method handles: the body of a lambda is right below the method that called it. `Method.invoke` and `Constructor.newInstance` throw an `IllegalArgumentException` for an argument of a wrong type, also after the program used a lambda; they threw an `InvocationTargetException`
* `AtomicInteger`, `AtomicLong` and the field updaters take about two fifths less time for an operation, and a comparison of arrays of bytes about a tenth less
* A load of a constant (a string, a class, or a number that is too large for the instruction itself) takes a third of the time it took. With it a comparison of arrays of bytes takes another eighth less time, and an access of a `ByteBuffer` 7% less
* An access through a `VarHandle`, and so an operation of `AtomicReference` or `AtomicBoolean`, takes about two fifths less time. A call that cannot be converted to the types of the handle throws a `WrongMethodTypeException` with the words of the JDK: `cannot convert MethodHandle(VarHandle,Cell,int)void to (VarHandle,Cell,String)void`
* A `switch` whose case is more than 32,767 bytes of code away from it, in a large method: the VM stopped. A `switch` is also faster: a loop with one in it takes about half the time, and a loop with a switch of forty keys far from each other a third
* A store of an object into an array takes about half the time it took, and a store into an array of an interface a twelfth. A copy of an array that has to ask about each element, as `list.toArray(new String[0])` does, takes less than half the time
* An exception that is caught more than 32,767 bytes of code from the start of its method, in a large method: the VM stopped. A throw of an exception that is there already also takes a third of the time it took
* A stack trace has up to 1,024 frames, as on the reference JVM: it had the newest 32. To make an exception also takes less than half the time it took
* A call through a method handle takes 8% less time
* A method handle of a method or of a field of an object, called on `null`, throws a `NullPointerException`: the VM stopped. A handle of more kinds can be called: `MethodHandles.identity`, `constant` and the handles made of them stopped the VM. A call through a method handle also takes another 30% less time, and joining strings with `+` 4% less
* `-Xjit`, the first part of a just-in-time compiler that is in work: the VM counts the calls and the loop rounds of each method. When the count of a method gets to the threshold, which is 5,000 unless `-XX:CompileThreshold` says, the VM compiles the method to machine code and runs that code from then on, and `-Xlog:jit` tells what became of the method. A method whose code has waited long for a field, a class or a method that the program had not used when the method was compiled is compiled again, with what the program has used since. `-Xcomp` compiles every method before its first call, and `-Xint` turns the compiler off. The code does constants, the loads and the stores of locals, the instructions of the operand stack, arithmetic, conversions, comparisons, branches and switches by itself, with what is on the operand stack in registers and the constants of the constant pool in the code itself, reads and writes a field and an element of an array where they are, makes an object and casts it by a short function, calls the code of a method from the code that calls it, has a small method in the code that calls it, with the small methods that it calls, and makes no call at all, also where the call is on an object, if the call has met objects of one class or of two, and does every other instruction still by the interpreter: a program gives the same results. A loop of arithmetic on locals takes a twenty-third of the machine instructions it takes interpreted, a loop that reads a static field a twentieth, a loop that reads a field of an object a thirteenth, one that reads an element of an array an eleventh, one that calls a small static method a thirtieth, and one that calls a small method on an object a fourteenth. A method takes 6 microseconds for each of its instructions to compile
* A copy of an array with `System.arraycopy` takes a third less time, a copy of a thousand bytes 45% less, and a copy that has to ask about each element, as `list.toArray(new String[0])` does, two fifths of the time it took. A clone of an array takes an eighth less time, and a clone of many bytes a third less. A copy between arrays of two types that have nothing in common, with an object in it, is refused in the words of the reference JVM: `arraycopy: type mismatch: can not copy java.lang.Integer[] into java.lang.String[]`
* Java code that the VM runs by itself, as a class initializer, a call by reflection before the program has a lambda, and an access through a `VarHandle`, takes no memory for its frames. An operation of `AtomicReference` takes 8% less time, a call by `Method.invoke` before the program has a lambda 7% less, and an exception that the VM makes, as a `NullPointerException`, a fifth less
* `Array.newInstance(Class, int...)`, which makes an array of many dimensions by reflection: it stopped the VM. `Array.newInstance(Class, int)` refuses what it has to refuse: it made an array of `void`, and stopped the VM for no component type and for a component type of 255 dimensions
* `Class.forName` with the name of a class of arrays, `[I` or `[Ljava.lang.String;`: it threw a `ClassNotFoundException`. A name that is no name of a class is refused with the message of the reference JVM, and so is a class that the bootstrap loader does not find. `Class.forName("I")` and `Class.forName("Ljava.lang.String;")` find no class: they gave `int.class` and `String.class`
* `MethodHandle.invoke` converts a call that is not written with the types of the handle, as `handle.asType` does: it boxes, unboxes, widens and casts the arguments and the result, and collects the last arguments for a method with a variable number of them. Such a call passed its arguments as they were, which gave wrong values or stopped the VM. `MethodHandle.invokeExact` with other types than the handle has throws a `WrongMethodTypeException`, as does an `invoke` that cannot be converted: it gave a wrong value or stopped the VM
* The build has Cranelift, the code generator of the just-in-time compiler that is in work, and needs Rust 1.98. It is the feature `jit` of the crate, on by default: `--no-default-features` builds a VM without it. With `-Xjit` the VM makes the code generator ready and has it try itself, and `-Xlog:jit` tells the machine that code is generated for.
* In a release build a simple instruction takes about a sixth less time, and a call about a tenth less: every instruction asked whether it is traced, with the log off. A release build now has no events of the level `trace`, so `RUST_LOG=trace` traces the instructions of a program only in a build with debug assertions

# 0.7.0

## What's Changed
* A garbage collector, contributed by Emad Fussi (@omd0) in #1041: precise, non-moving mark and sweep, with the heap held to `-Xmx`, weak, soft and phantom references, JNI local, global and weak global references, and `-Xlog:gc`
* Finalization, which `--finalization=disabled` turns off
* The interpreter is about ten times as fast, and a hello world starts in a fifth of the time
* An object takes a quarter to a tenth of the memory it took
* `synchronized` methods
* `ClassCastException`, `ArrayStoreException`, `ArithmeticException` on division by zero, `NegativeArraySizeException` and `StackOverflowError`
* Options `-Xms` and `-Xss`
* JNI: `RegisterNatives`, `DefineClass`, monitors, direct byte buffers, critical access to arrays, variadic calls, reflected methods and fields
* `java.io.File`: renaming, making and deleting directories, times, permissions and disk space
* `Unsafe`: copying and setting raw memory, atomic compare-and-swap on it, `fullFence`
* Reflection: generic signatures, annotations of fields and annotation defaults
* System properties of the host: locale, user, architecture and encodings
* A thread that was unparked is always woken: a pool of threads could hang


# 0.6.0

## What's Changed
* Java Native Interface: loading shared libraries and a broad set of JNI functions (strings, arrays, fields, method calls, exceptions, class lookup)
* Multithreading: proper main thread, monitors, `wait`/`notify`/`notifyAll`, thread interruption, `Thread.State`, safe-points
* `-cp` and `-jar` options, `-ea`/`-da`/`-esa`/`-dsa` assertion options
* Helpful NullPointerExceptions (JEP 358)
* Support for JDK 26 and 27 core library classes (jimage format 1.1)
* Extended `java.io`/`java.nio` support: `RandomAccessFile`, `File` directory listing, memory-mapped files, `FileChannel`
* Reflection improvements: `Class.getPermittedSubclasses0`, HotSpot-compatible `Reflection.getCallerClass`, boxing of primitive results
* Monotonic `System.nanoTime` and wall clock before 1970
* Locales, `ClassLoader`, shutdown hooks
* Switch to the `jclassmodel` crate
* Fixes for big-endian platforms and Windows


# 0.5.0

## What's Changed
* Switch to java 25 (LTS) core library classes
* Improve exception handling
* Fixes for big-endian platforms


# 0.4.0

## What's Changed
* Native methods `System.nanoTime()`, `Class.getDeclaredMethod(...)`, `Class.getDeclaredConstructor(...)`, `Class.getMethods()`, `Class.getFields()`
* Support for `invokedynamic` instruction and `java.lang.invoke` package (including support for lambdas, stream API, records)
* Basic support of `java.util.zip` package


# 0.3.0

## What's Changed
* Integrated the `jimage-rs` crate for reading JDK image files
* Replaced bundled classes with core library classes from the installed JDK


# 0.2.1

## What's Changed
* Rework installation
* Polishing readme


# 0.2.0

## What's Changed
* Added support for opcodes: `nop`, `dup2_x1`, `dup2_x2`, `swap`, `frem`, `fneg`, `dneg`, `d2f`, `goto_w`
* Added option for installing and removing standard library classes
* Refactored Library API


# 0.1.0

## What's Added
Added support for
* nearly all JVM bytecode instructions
* static initialization
* polymorphism
* exceptions
* program arguments
* core standard library classes
