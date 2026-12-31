# rusty-jvm
![Platform][platforms-image]
[![Crate][crate-image]][crate-link]
[![Docs][docs-image]][docs-link]
[![Build Status][ci-image]][ci-link]
![License][license-image]
[![codecov][code-cov-image]][code-cov-link]
[![dependency status][dep-status-image]][dep-status-link]

## Introduction

This project is a Java Virtual Machine (JVM) implemented in Rust, built to run Java programs independently of existing JVMs.
Everything related to Java is implemented from scratch.
The current version executes Java bytecode in interpreted mode. A Just-In-Time (JIT) compiler is in work: `-Xjit` turns on what there is of it.
Objects that are no longer reachable are reclaimed by a mark and sweep garbage collector.

## Implemented Key Features

- 100% of actual opcodes ([JVMS §6][jvms-6])
- Lambda Expressions ([JLS §15.27][jls-15.27])
- Static initialization ([JVMS §5.5][jvms-5.5], [implementation details](docs/class_static_initialization.md))
- Polymorphic models ([JLS §8.4.8][jls-8.4.8])
- Single- and multi-dimensional arrays ([JLS §10][jls-10])
- Exceptions ([JLS §11][jls-11])
- Record Classes ([JVMS §8.10][jls-8.10])
- Type casting ([JLS §5.5][jls-5.5])
- Program arguments ([JLS §12.1.4][jls-12.1.4])
- Assertions ([JLS §14.10][jls-14.10])
- [Multithreading][java.lang.thread-api]
- Garbage collection, with the heap sizes `-Xms` and `-Xmx` set, weak, soft and phantom references and finalization ([implementation details](docs/garbage_collection.md))
- [Dynamic Language Support][java.lang.invoke-api] (partially)
- [Stream API][java.util.stream-api] (partially)
- [Reflection][java.lang.reflect-api] (some features)
- [java.io][java.io-api] (partially)
- [java.nio][java.nio-api] (partially)
- [java.util.zip][java.util.zip-api] (partially)
- [java.lang.System][java.lang.system-api] (most features)
- [java.lang.management][java.lang.management-api], also from outside: [watch a program with JConsole](docs/management.md)
- [Java Object Serialization][java-serialization] and remote calls (RMI) over TCP on Linux and macOS
- [JAR-files][jar] loading and execution
- [Shared libraries loading and execution][jni-lib-load] (partially)
- [Java Native Interface Functions][jni-funcs] (partially)

See [integration tests](tests/test_data) for broader examples of supported Java features.

## Architecture

rusty-jvm is structured around six high-level concerns:

```mermaid
graph TD
    CLI["CLI / Library API"]
    VM["JVM Bootstrap"]
    CL["Class Loader"]
    HEAP["Heap"]
    INTERP["Bytecode Interpreter"]
    JNI["JNI Bridge"]

    CLI --> VM
    VM --> CL & HEAP & INTERP
    INTERP --> CL & HEAP & JNI
    JNI --> CL & HEAP
```

See [architecture.md](docs/architecture.md) for detailed diagrams covering the
class-loading pipeline, heap memory model, execution loop, vtable dispatch, and JNI bridge.

## Design Decisions
See [design-decisions.md](docs/design-decisions.md) for a detailed description of the design decisions made in this project.

## Sub-crates

The project is organised as a Cargo workspace.
Components with well-defined, reusable APIs are published as independent crates:

| Crate | Description |
|---|---|
| [`jclassfile`](jclassfile/) | `.class` file parser, mirroring [JVMS §4][jvms-4] |
| [`jclassmodel`](jclassmodel/) | Runtime-friendly view over a parsed class file |
| [`jdescriptor`](jdescriptor/) | JVM type-descriptor and method-signature parser |
| [`jimage-rs`](jimage-rs/) | Reader for JDK `.jimage` archive files |
| [`jniname`](jniname/) | JNI name-mangling utilities |

The VM consumes class files through `jclassmodel`, which resolves constant-pool indexes, keys
methods by name and descriptor, and groups attributes by kind. `jclassfile` is its private
dependency and is not used by the VM directly.

```mermaid
graph TD
    JVM["rusty-jvm"]
    JCM["jclassmodel\n- runtime class view"]
    JCF["jclassfile\n- class-file parser"]
    JD["jdescriptor\n- type-descriptor parser"]
    JI["jimage-rs\n- jimage-archive reader"]
    JN["jniname\n- JNI name-mangling"]

    JVM --> JCM & JD & JI & JN
    JCM --> JCF & JD
    JN --> JD
```

## Roadmap

1. **JIT Compilation** — profile-guided native code generation for hot methods.

## Java Standard Library Classes

This project relies on standard library classes from the **JDK 25 (LTS) or newer**.
To run the Java code, you must have **JDK 25 or newer** installed on your machine and ensure the `JAVA_HOME` environment variable is properly set.

## Getting Started

### Prerequisites

Ensure the following are set up:

- A machine running **Windows**, **MacOS**, or **Linux**
- **Rust** 1.98 or newer installed
- **JDK 25 or newer** installed with the `JAVA_HOME` environment variable set

### Installation

Install the latest release from [crates.io][crate-link]:
```sh
cargo install rusty-jvm
```

The just-in-time compiler, which is in work, is a feature of the crate that is on by default.
A build without it has none of the crates of its code generator:
```sh
cargo install rusty-jvm --no-default-features
```

### Example Program: Count Fruits
Create a file named `FruitCount.java` with the following content:
```java
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.stream.Collectors;

public class FruitCount {
    public static void main(String[] args) {
        List<String> fruits = List.of("apple", "banana", "apple", "orange", "banana", "apple");

        Map<String, Long> counts = fruits.stream()
                .collect(Collectors.groupingBy(Function.identity(), Collectors.counting()));

        System.out.println(counts);
    }
}
```

#### Steps to Run

1. Compile the program using the Java compiler:
   ```sh
   javac FruitCount.java
   ```

2. Run it using rusty-jvm:
   ```sh
   rusty-jvm FruitCount
   ```
   Or, from a clone of this repository:
   ```sh
   cargo run -- FruitCount
   ```

### Command-Line Options

```
rusty-jvm [options] <mainclass> [args...]
rusty-jvm [options] -jar <jarfile> [args...]
```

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
| `-Xjit` | Turn the just-in-time compiler on. It is in work: it counts the calls and the loop rounds of each method, and compiles a method that gets hot to machine code. The code does a part of the instructions by itself, and the others still by the interpreter. A program gives the same results. Loops, fields, arrays and calls are faster with it |
| `-Xint` | Turn the just-in-time compiler off, which it is by default |
| `-Xcomp` | With `-Xjit`: compile every method before its first call |
| `-XX:CompileThreshold=<n>` | With `-Xjit`: how many calls and loop rounds make a method hot, 5,000 by default |
| `-XX:-Inline` | With `-Xjit`: make every call, where compiled code has the small methods that it calls in itself |
| `-Xlog:jit` | With `-Xjit`: log the machine that code is generated for, and what became of every method that is compiled |
| `--finalization=enabled`, `--finalization=disabled` | Run finalizers, or do not; enabled by default |
| `-ea`, `-ea:<package>...`, `-ea:<class>`, `-enableassertions` | Enable assertions, optionally for a package or class only |
| `-da`, `-da:<package>...`, `-da:<class>`, `-disableassertions` | Disable assertions, optionally for a package or class only |
| `-esa`, `-enablesystemassertions` | Enable assertions in system classes |
| `-dsa`, `-disablesystemassertions` | Disable assertions in system classes |
| `-h`, `--help` | Show the help message |
| `-V`, `--version` | Show version information |

### Watching a Program with JConsole

`jconsole` of the JDK shows the heap, the threads and the beans of a program that runs on `rusty-jvm`:

```sh
rusty-jvm -Dcom.sun.management.jmxremote.port=9010 \
          -Dcom.sun.management.jmxremote.host=127.0.0.1 \
          -Djava.rmi.server.hostname=127.0.0.1 \
          -Dcom.sun.management.jmxremote.authenticate=false \
          -Dcom.sun.management.jmxremote.ssl=false Main
"$JAVA_HOME/bin/jconsole" 127.0.0.1:9010
```

With no password and no encryption, let the program listen on this machine only, as above.

![JConsole with the heap, the threads, the classes and the CPU usage of a program on rusty-jvm](docs/images/jconsole-overview.png)

[docs/management.md](docs/management.md) tells what each bean gives, and what is not there yet.

## License
`rusty-jvm` is licensed under the [MIT License](LICENSE).

## Contributing

Contributions are welcome!
See [CONTRIBUTING.md](CONTRIBUTING.md) for how to build the project, add integration tests,
and implement new native methods.

[//]: # (links)
[platforms-image]: https://img.shields.io/badge/platforms-Linux%20%7C%20MacOS%20%7C%20Windows-blue
[crate-image]: https://img.shields.io/crates/v/rusty-jvm.svg
[crate-link]: https://crates.io/crates/rusty-jvm
[docs-image]: https://docs.rs/rusty-jvm/badge.svg
[docs-link]: https://docs.rs/rusty-jvm
[ci-image]: https://github.com/hextriclosan/rusty-jvm/actions/workflows/rust.yml/badge.svg
[ci-link]: https://github.com/hextriclosan/rusty-jvm/actions
[license-image]: https://img.shields.io/github/license/hextriclosan/rusty-jvm
[code-cov-image]: https://codecov.io/gh/hextriclosan/rusty-jvm/branch/main/graph/badge.svg
[code-cov-link]: https://codecov.io/gh/hextriclosan/rusty-jvm
[dep-status-image]: https://deps.rs/repo/github/hextriclosan/rusty-jvm/status.svg
[dep-status-link]: https://deps.rs/repo/github/hextriclosan/rusty-jvm

[jvms-4]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-4.html
[jvms-5.5]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-5.html#jvms-5.5
[jvms-6]: https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-6.html
[jls-5.5]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-5.html#jls-5.5
[jls-8.4.8]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-8.html#jls-8.4.8
[jls-8.10]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-8.html#jls-8.10
[jls-10]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-10.html
[jls-11]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-11.html
[jls-12.1.4]: https://docs.oracle.com/javase/specs/jls/se25/html/jls-12.html#jls-12.1.4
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
[java.lang.system-api]: https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/lang/System.html
[jar]: https://docs.oracle.com/en/java/javase/25/docs/specs/jar/jar.html
[jni-lib-load]: https://docs.oracle.com/en/java/javase/25/docs/specs/jni/design.html#compiling-loading-and-linking-native-methods
[jni-funcs]: https://docs.oracle.com/en/java/javase/25/docs/specs/jni/functions.html
