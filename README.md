<p align="center">
  <picture><img src="docs/images/banner.svg" alt="rusty-jvm: a Java Virtual Machine, from scratch, in Rust. Its own interpreter, JIT compiler and garbage collector. It is complete enough to run the server of Minecraft." width="100%"></picture>
</p>

<div align="center">

[![Crate][crate-image]][crate-link] [![Build Status][ci-image]][ci-link] [![codecov][code-cov-image]][code-cov-link] [![Docs][docs-image]][docs-link] ![License][license-image]

**[Try it](#-try-it-in-one-minute)** · **[What runs](#-what-runs)** · **[How it works](#-how-it-works)** · **[Speed](#-how-fast-is-it)** · **[Contribute](#-contributing)**

</div>

`rusty-jvm` runs Java programs without `java`. It reads `.class` files and JARs, interprets their
bytecode, compiles the hot methods to machine code and collects the garbage. All of that is
written from scratch in Rust: there is no code of another JVM in it.

How do you test a new JVM? You give it one of the most demanding Java programs that everybody
knows. This is the real, unmodified server of Minecraft:

<p align="center">
  <picture><img src="docs/images/minecraft-server.svg" alt="A terminal: rusty-jvm -jar server.jar nogui starts a Minecraft server, which reports Done" width="860"></picture>
</p>

> **Is it faster than OpenJDK?** Not yet: OpenJDK runs the same server about 17 times faster. To host
> a server for your friends, use OpenJDK. To see how a JVM works inside, you are in the right place.

| 🦀 **~85,000 lines of Rust** | ☕ **Every opcode of Java** | ✅ **1,600 tests** | 🖥️ **Four platforms** |
|:---:|:---:|:---:|:---:|
| interpreter, compiler, collector, class loader, threads and JNI | lambdas, records, pattern matching, streams, reflection | and a Java program has to print here what it prints on OpenJDK | Linux, macOS and Windows, and big-endian s390x in CI |

### Who is it for?

| You want to | Use |
|---|---|
| learn how a JVM, a JIT compiler or a garbage collector works | 🦀 **rusty-jvm** |
| run Java inside a Rust program | 🦀 **rusty-jvm** |
| follow the race to catch OpenJDK, or join it | 🦀 **rusty-jvm** |
| run a server in production | ☕ OpenJDK |

> [!TIP]
> The race has started: a tick of that server took 137 ms, and [takes 36 ms now](#-how-fast-is-it).
> **Give the project a ⭐** to follow it, and to help others find it.

## 🚀 Try it in one minute

You need [Rust](https://rustup.rs) 1.98 or newer, and a JDK 25 or newer with `JAVA_HOME` set:
`rusty-jvm` takes the class library of Java from there.

```sh
cargo install --locked --git https://github.com/hextriclosan/rusty-jvm rusty-jvm
```

Save this as `FruitCount.java`:

```java
import java.util.List;
import java.util.function.Function;
import java.util.stream.Collectors;

public class FruitCount {
    public static void main(String[] args) {
        var fruits = List.of("apple", "banana", "apple", "orange", "banana", "apple");
        System.out.println(fruits.stream()
                .collect(Collectors.groupingBy(Function.identity(), Collectors.counting())));
    }
}
```

```console
$ javac FruitCount.java
$ rusty-jvm FruitCount
{orange=1, banana=2, apple=3}
```

<details>
<summary><b>⛏️ Run a Minecraft server</b></summary>

<br>

Get `server.jar` from [minecraft.net](https://www.minecraft.net/en-us/download/server), and put it in
a directory of its own. Then:

```sh
rusty-jvm -jar server.jar nogui
```

The first run ends with a request to accept the [EULA](https://aka.ms/MinecraftEULA) in `eula.txt`.
After that the server starts, and answers on port 25565. It was tested with server 26.4.1 and JDK 26.

</details>

<details>
<summary><b>📦 Install the last release from crates.io</b></summary>

<br>

```sh
cargo install rusty-jvm
```

The release is older than this page. The [changelog](CHANGELOG.md) tells what came after it. The
just-in-time compiler is a feature of the crate that is on by default. A build without it has
none of the crates of its code generator:

```sh
cargo install --locked --git https://github.com/hextriclosan/rusty-jvm rusty-jvm --no-default-features
```

</details>

## ✨ What runs

| | What works today |
|---|---|
| ⛏️ **Real programs** | a Minecraft server, JAR files, programs with many threads, sockets and files |
| ☕ **The language** | lambdas, records, streams, exceptions, assertions, switch on patterns |
| 🧵 **Threads** | one thread of the system for each, `synchronized`, `java.util.concurrent` |
| ♻️ **Memory** | a garbage collector with `-Xmx` and `-Xms`, weak, soft and phantom references, finalizers |
| ⚡ **Machine code** | a just-in-time compiler for hot methods, on [Cranelift](https://cranelift.dev) |
| 🔌 **Native code** | JNI: load a library, call it, and be called by it |
| 🔍 **Tools** | JConsole, `jstack`, `jmap` and `jcmd` connect to a running program |

<p align="center">
  <img src="docs/images/jconsole-overview.png" alt="JConsole with the heap, the threads, the classes and the CPU usage of a program on rusty-jvm" width="720"><br>
  <em>JConsole of the JDK, connected to a program on rusty-jvm. Each drop of the heap is a garbage collection.
  <a href="docs/management.md">How to connect it</a></em>
</p>

<details>
<summary><b>The full list, with links to the specification</b></summary>

<br>

**The language and the bytecode**

- Every opcode of today's class files ([JVMS §6][jvms-6]), and dynamic constants
- Lambda expressions ([JLS §15.27][jls-15.27]), records ([JLS §8.10][jls-8.10]), `switch` with patterns ([JLS §14.11][jls-14.11])
- Inheritance and overriding ([JLS §8.4.8][jls-8.4.8]), casts ([JLS §5.5][jls-5.5]), arrays of any number of dimensions ([JLS §10][jls-10])
- Initialization of classes ([JVMS §5.5][jvms-5.5], [how it works](docs/class_static_initialization.md))
- Exceptions ([JLS §11][jls-11]), with the stack traces of OpenJDK and its [helpful messages for null](https://openjdk.org/jeps/358) (most of them)
- Assertions ([JLS §14.10][jls-14.10])

**The VM**

- A just-in-time compiler ([how it works](docs/jit.md))
- A garbage collector, with `-Xms` and `-Xmx`, weak, soft and phantom references, and finalization ([how it works](docs/garbage_collection.md))
- [Threads][java.lang.thread-api], monitors, `java.util.concurrent`, virtual threads and scoped values ([how threads work](docs/threading.md))
- Programs in directories and [JAR files][jar], with class loaders of their own
- All 232 functions of [JNI][jni-funcs] that native code calls, and the loading of [native libraries][jni-lib-load]

**The class library**

- [Method handles and `VarHandle`][java.lang.invoke-api], [reflection][java.lang.reflect-api] with proxies, annotations and hidden classes, `StackWalker`, the class file API
- [Streams][java.util.stream-api], also parallel ones, collections, regular expressions, `java.time`, formats and locales
- [Files][java.io-api] and [channels][java.nio-api]: mapped files, locks, links, attributes, and a watch on a directory
- TCP sockets, `Selector`, the HTTP client and server of the JDK and `URLConnection`, on Linux and macOS
- Other processes: `ProcessBuilder` and `ProcessHandle`, on Linux and macOS
- [Compression][java.util.zip-api], ZIP files as file systems, digests, ciphers and signatures, XML
- `javac`, by `javax.tools`
- [Java Object Serialization][java-serialization], and remote calls (RMI) over TCP on Linux and macOS
- [`java.lang.management`][java.lang.management-api], also from outside: [watch a program with JConsole](docs/management.md)

**Not there yet**

- UDP and Unix domain sockets, and any socket on Windows
- Calls of native code by `java.lang.foreign`. Its memory segments work
- AWT and Swing
- Threads of native code that attach themselves to the VM
- Two classes of one name, from two class loaders

See [integration tests](tests/test_data) for broader examples of supported Java features.

</details>

## 🧠 How it works

```mermaid
flowchart LR
    A["☕ .class and JAR files"] --> B["Class loader"]
    J["📚 class library<br/>of your JDK"] --> B
    B --> C["Interpreter<br/>every method starts here"]
    C -- "a method gets hot" --> D["⚡ JIT compiler<br/>Cranelift"]
    D --> E["Machine code"]
    E -- "something rare happens" --> C
    C & E <--> H["Heap"]
    G["♻️ Garbage collector"] --> H
    C <--> N["🔌 JNI and<br/>native methods"]
```

Each part has a document that tells how it works, with diagrams:

| To learn about | Read |
|---|---|
| the whole: modules, class loading, calls, frames | [architecture.md](docs/architecture.md) |
| how bytecode becomes machine code | [jit.md](docs/jit.md) |
| how garbage is found while threads run | [garbage_collection.md](docs/garbage_collection.md) |
| threads, monitors and safepoints | [threading.md](docs/threading.md) |
| what an object looks like in memory | [object_layout.md](docs/object_layout.md) |
| why it is built like this | [design-decisions.md](docs/design-decisions.md) |

## 📈 How fast is it?

OpenJDK is the goal, and it is still far ahead. The server of Minecraft is how the distance is
measured: it does its work in ticks, and has 50 ms for each. With 300 mobs in 256 chunks:

<p align="center">
  <picture><img src="docs/images/tick-time.svg" alt="Time of a server tick after each step of the compiler: 137, 93, 71, 60, 50, 42 and 36 ms. OpenJDK, the target, takes 2.1 ms. A server has 50 ms for a tick." width="860"></picture>
</p>

The next mark is 6.4 ms, which OpenJDK takes with its first compiler alone.
[docs/jit.md](docs/jit.md) has the plan, each step and its measurement.

Hot methods are compiled by default. With `-Xint` every method is interpreted.

## 🛠️ Command line

```sh
rusty-jvm [options] <mainclass> [args...]
rusty-jvm [options] -jar <jarfile> [args...]
```

The options have the names that they have in `java`: `-cp`, `-Xmx`, `-D`, `-ea`, `-Xlog:gc` and more.

<details>
<summary><b>All options</b></summary>

<br>

| Option | Description |
|---|---|
| `-cp <path>`, `-classpath <path>` | Class search path of directories and JAR files |
| `-jar <jarfile>` | Run the main class of a JAR file (from its manifest) |
| `-D<name>=<value>` | Set a system property |
| `-Xmx<size>` | Maximum size of the heap, such as `-Xmx512m` |
| `-Xms<size>` | Size the heap starts with |
| `-Xss<size>` | Size of the stack of a thread |
| `-Xlog:gc` | Log every garbage collection |
| `-XX:ParallelGCThreads=<n>` | How many threads collect the garbage of a large heap: as many as the machine has processors by default, up to 8 |
| `-Xint` | Turn the just-in-time compiler off: every method is interpreted. A program gives the same results |
| `-Xjit` | Turn the just-in-time compiler on, as it is by default: it counts the calls and the loop rounds of each method, and compiles a method that gets hot to machine code |
| `-Xcomp` | Compile every method before its first call |
| `-XX:CompileThreshold=<n>` | How many calls and loop rounds make a method hot, 5,000 by default |
| `-XX:-Inline` | Make every call, where compiled code has the small methods that it calls in itself |
| `-Xlog:jit` | Log the machine that code is generated for, and what became of every method that is compiled |
| `--finalization=enabled`, `--finalization=disabled` | Run finalizers, or do not; enabled by default |
| `-ea`, `-ea:<package>...`, `-ea:<class>`, `-enableassertions` | Enable assertions, optionally for a package or class only |
| `-da`, `-da:<package>...`, `-da:<class>`, `-disableassertions` | Disable assertions, optionally for a package or class only |
| `-esa`, `-enablesystemassertions` | Enable assertions in system classes |
| `-dsa`, `-disablesystemassertions` | Disable assertions in system classes |
| `-h`, `--help` | Show the help message |
| `-V`, `--version` | Show version information |

</details>

## 🧩 The parts as crates

The parts that are of use to others are crates of their own:

| Crate | What it does |
|---|---|
| [`jclassfile`](jclassfile/) | reads `.class` files, as [JVMS §4][jvms-4] describes them |
| [`jclassmodel`](jclassmodel/) | gives a class file as a running VM needs it |
| [`jdescriptor`](jdescriptor/) | reads the descriptors of types and methods |
| [`jimage-rs`](jimage-rs/) | reads the `jimage` archive of a JDK |
| [`jniname`](jniname/) | makes the names of JNI functions |

## 🤝 Contributing

A JVM has room for everyone: a native method that is missing is often twenty lines of Rust, and
the collector and the compiler have enough for the rest of us. [CONTRIBUTING.md](CONTRIBUTING.md)
tells how to build the project, add a test and write a native method. Did a program of yours fail?
[Open an issue](https://github.com/hextriclosan/rusty-jvm/issues): that is how the next feature is found.

## 📄 License

[MIT](LICENSE)

<sub>Java is a trademark of Oracle, and Minecraft is a trademark of Microsoft. This project is not
affiliated with either of them.</sub>

[//]: # (links)
[crate-image]: https://img.shields.io/crates/v/rusty-jvm.svg
[crate-link]: https://crates.io/crates/rusty-jvm
[docs-image]: https://docs.rs/rusty-jvm/badge.svg
[docs-link]: https://docs.rs/rusty-jvm
[ci-image]: https://github.com/hextriclosan/rusty-jvm/actions/workflows/rust.yml/badge.svg
[ci-link]: https://github.com/hextriclosan/rusty-jvm/actions
[license-image]: https://img.shields.io/github/license/hextriclosan/rusty-jvm
[code-cov-image]: https://codecov.io/gh/hextriclosan/rusty-jvm/branch/main/graph/badge.svg
[code-cov-link]: https://codecov.io/gh/hextriclosan/rusty-jvm

[jvms-4]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-4.html
[jvms-5.5]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-5.html#jvms-5.5
[jvms-6]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-6.html
[jls-5.5]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-5.html#jls-5.5
[jls-8.4.8]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-8.html#jls-8.4.8
[jls-8.10]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-8.html#jls-8.10
[jls-10]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-10.html
[jls-11]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-11.html
[jls-14.11]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-14.html#jls-14.11
[jls-14.10]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-14.html#jls-14.10
[jls-15.27]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-15.html#jls-15.27
[java.util.stream-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/stream/package-summary.html
[java.io-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/io/package-summary.html
[java.nio-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/nio/package-summary.html
[java.lang.invoke-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/lang/invoke/package-summary.html
[java.lang.reflect-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/lang/reflect/package-summary.html
[java.lang.thread-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/lang/Thread.html
[java.util.zip-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/util/zip/package-summary.html
[java-serialization]: https://docs.oracle.com/en/java/javase/25/docs/specs/serialization/index.html
[java.lang.management-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.management/java/lang/management/package-summary.html
[jar]: https://docs.oracle.com/en/java/javase/25/docs/specs/jar/jar.html
[jni-lib-load]: https://docs.oracle.com/en/java/javase/25/docs/specs/jni/design.html#compiling-loading-and-linking-native-methods
[jni-funcs]: https://docs.oracle.com/en/java/javase/25/docs/specs/jni/functions.html
