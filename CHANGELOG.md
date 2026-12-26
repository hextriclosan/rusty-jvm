# Unreleased

## What's Changed
* `-Xmx` sets the maximum heap size, which `Runtime.maxMemory()` reports. The first part of the garbage collector contributed by Emad Fussi (@omd0) in #1041
* JNI local, global and weak global references: `NewLocalRef`, `NewGlobalRef`, `NewWeakGlobalRef` and their `Delete` counterparts, `PushLocalFrame`, `PopLocalFrame`, `EnsureLocalCapacity` and `GetObjectRefType`. The second part of the garbage collector contributed by Emad Fussi (@omd0) in #1041
* `System.gc()` stops every thread at a safepoint and starts them again, whether they run or are blocked in `sleep`, `wait`, `park`, a read or a write; nothing is collected yet. The third part of the garbage collector contributed by Emad Fussi (@omd0) in #1041
* `System.gc()` collects the garbage: a precise, non-moving mark and sweep collector takes the objects that nothing can reach off the heap, and clears weak global JNI references to them. `-XX:+GCStressAtSafepoints` collects at every safepoint poll, for testing. The fourth part of the garbage collector contributed by Emad Fussi (@omd0) in #1041
* The heap is held to its limit: it is collected when it is full, without `System.gc()` being called, and a program that keeps more than `-Xmx` allows gets an `OutOfMemoryError`. `Runtime.totalMemory()` and `Runtime.freeMemory()` report the heap as it is, and `-Xlog:gc` logs every collection. The fifth part of the garbage collector contributed by Emad Fussi (@omd0) in #1041
* Weak, soft and phantom references are cleared when the objects they refer to are collected, and get to their queues: a `WeakHashMap` drops its entries, a `Cleaner` runs its actions, and a file or a mapping that was never closed is closed once its stream or buffer is collected. Soft references are kept until the heap has no room left, and are all cleared before an `OutOfMemoryError`. The sixth part of the garbage collector contributed by Emad Fussi (@omd0) in #1041
* The heap is collected while a thread is in the native code of a library, or blocked in a read or a write through a file channel on Windows: such a thread no longer keeps every other thread waiting for it. The seventh part of the garbage collector contributed by Emad Fussi (@omd0) in #1041
* `-Xms` sets what the heap starts with, which `Runtime.totalMemory()` reports and no collection takes it below
* What native code allocates through the JNI, and the objects reflection and method handles make with a constructor, are held to the limit of the heap like what `new` makes: the heap is collected when it is full of them, and an `OutOfMemoryError` is thrown when there is no room. The eighth part of the garbage collector contributed by Emad Fussi (@omd0) in #1041
* A frame no longer holds the object a local variable left behind in its slot: what a variable declared in a loop, a branch or a try block referred to is collected once the method is past it, as HotSpot's interpreter has it
* Objects are finalized: an object of a class that overrides `finalize()` is handed to the Finalizer thread when nothing refers to it anymore, and collected only after its finalizer has run. Phantom references are cleared after that, weak ones before. `--finalization=disabled` turns it off
* An object takes a quarter to a tenth of the memory it took: the fields of an instance are kept in one block of words, and their names once per class. Writing a field and comparing and swapping one take no lock
* An array no longer carries the name of its type: every object is some 25 bytes smaller for it, and a small array some 45
* Reading and writing a field of an object is four times as fast: `getfield` and `putfield` find their field by name the first time they run, and keep the place for every time after
* A program may make any number of objects in its life: the number the VM knows an object by goes to a new object once the object is collected. A number was never used twice before, and there are two billion of them
* The elements of an array are written with no lock, and compared and swapped in one instruction, as the fields of an object are. A thread blocked reading a file into an array or writing one out of it holds nothing of the heap meanwhile
* A thread that was unparked is woken by it: the permit of `LockSupport` is the thread's own, where a `Thread.sleep` or the VM's own waiting could take it and leave the thread parked for good, a pool of threads with it
* An object is found by its reference with no lock and nothing hashed: the heap keeps its objects in a table with a slot for every reference. An object takes some 20 bytes less of the process for it, and the memory of the process no longer peaks as the heap grows
* The interpreter runs a loop thirteen times as fast, a call four times, and code of the class library two to three times: for every instruction it ran it made two errors it had no use for, copied the name of the class and looked up the line of the instruction
* A call is two to three times as fast, and a program starts in seven tenths of the time: an instruction that calls reads the names of its method out of the constants the first time it runs, and keeps the method it found for every time after, one for each class of object it is run on. A program takes a megabyte or two more for it
* A call is twice as fast again, and takes no memory of its own: a frame has its locals and its operand stack in one piece of memory, which it takes over from a frame that returned, and it refers to what the frames of its method have in common, where it held six parts of that by count. A loop of calls runs in half to seven tenths of the time, and a loop with none in five sixths
* Reading and writing a static field takes what any other instruction does, where it took thirty times that: `getstatic` and `putstatic` find their field the first time they run, once its class is initialized, and keep it for every time after. A static field is one word, read and written with no lock, as a field of an object is
* An element of an array is loaded and stored in two fifths of the time, with one look at the array and no memory taken for the value. `System.arraycopy` copies the elements of an array by the lot, where it took each one out and put it in: a thousand of them in a twelfth of the time
* A loop that calls a native method runs in a quarter to a tenth of the time: the function, how it is called and the class a static method is handed are found the first time and kept with the method, where every call put the name of the method together, encoded it as the JNI has it, parsed its descriptor and looked the function up by text. A program that builds strings runs in two fifths of the time
* A static native method is called by the name of a class below the one that declares it, as `MyThread.currentThread()`: such a call failed to find the method
* `java.lang.reflect.Array.getLength()` gives the length of an array, and throws for an object that is none as HotSpot does
* An array of a negative length is a `NegativeArraySizeException`, and an array longer than any array can be is an `OutOfMemoryError`, whether `new` or `Array.newInstance()` asks for it
* `--help` and `--version` are served wherever they are among the options before the main class, as `java` serves them, not only as the first argument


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
