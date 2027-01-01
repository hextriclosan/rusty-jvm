package samples.javacore.compiler;

import java.io.StringWriter;
import java.net.URI;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.MessageDigest;
import java.util.Comparator;
import java.util.HexFormat;
import java.util.List;
import java.util.stream.Stream;
import javax.tools.Diagnostic;
import javax.tools.DiagnosticCollector;
import javax.tools.JavaCompiler;
import javax.tools.JavaFileObject;
import javax.tools.SimpleJavaFileObject;
import javax.tools.StandardJavaFileManager;
import javax.tools.ToolProvider;

/** {@code javac} as a library: it compiles a program, which then runs, and tells what is wrong. */
public class JavaCompilerExample {
    private static final String SHAPES = """
            import java.util.*;
            import java.util.function.*;

            public class Shapes implements Supplier<String> {
                sealed interface Shape permits Circle, Square {}
                record Circle(double radius) implements Shape {}
                record Square(double side) implements Shape {}
                enum Color { RED, GREEN { @Override int weight() { return 2; } }; int weight() { return 1; } }

                static double area(Shape shape) {
                    return switch (shape) {
                        case Circle(var radius) when radius > 10 -> -1;
                        case Circle(var radius) -> 3 * radius * radius;
                        case Square square -> square.side() * square.side();
                    };
                }

                @Override
                public String get() {
                    var out = new StringJoiner(", ");
                    for (Shape shape : List.of(new Circle(2), new Square(3), new Circle(11))) {
                        out.add(shape + " " + area(shape));
                    }
                    Arrays.stream(Color.values()).map(c -> c.name() + c.weight()).forEach(out::add);
                    try (AutoCloseable last = () -> out.add("closed")) {
                        out.add("open");
                    } catch (Exception e) {
                        throw new IllegalStateException(e);
                    }
                    return out.toString();
                }
            }
            """;
    private static final String WRONG = """
            class Wrong {
                int number() { return "text"; }
                void call() { missing(); }
                final int set;
            }
            """;

    public static void main(String[] args) throws Exception {
        Path directory = Files.createTempDirectory("java-compiler");
        try {
            System.out.println("compiled: " + compile(directory, "Shapes", SHAPES));
            try (Stream<Path> files = Files.list(directory)) {
                for (Path file : files.sorted(Comparator.comparing(Path::toString)).toList()) {
                    byte[] digest = MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(file));
                    System.out.println(file.getFileName() + " " + HexFormat.of().formatHex(digest, 0, 8));
                }
            }
            Class<?> shapes = new ClassLoader(JavaCompilerExample.class.getClassLoader()) {
                @Override
                protected Class<?> findClass(String name) throws ClassNotFoundException {
                    try {
                        byte[] bytes = Files.readAllBytes(directory.resolve(name + ".class"));
                        return defineClass(name, bytes, 0, bytes.length);
                    } catch (java.io.IOException e) {
                        throw new ClassNotFoundException(name, e);
                    }
                }
            }.loadClass("Shapes");
            System.out.println(((java.util.function.Supplier<?>) shapes.getConstructor().newInstance()).get());
            System.out.println("compiled: " + compile(directory, "Wrong", WRONG));
        } finally {
            try (Stream<Path> files = Files.walk(directory)) {
                for (Path file : files.sorted(Comparator.reverseOrder()).toList()) {
                    Files.delete(file);
                }
            }
        }
    }

    private static boolean compile(Path directory, String name, String source) throws Exception {
        JavaCompiler compiler = ToolProvider.getSystemJavaCompiler();
        DiagnosticCollector<JavaFileObject> found = new DiagnosticCollector<>();
        JavaFileObject file = new SimpleJavaFileObject(URI.create("string:///" + name + ".java"), JavaFileObject.Kind.SOURCE) {
            @Override
            public CharSequence getCharContent(boolean ignoreEncodingErrors) {
                return source;
            }
        };
        StringWriter out = new StringWriter();
        boolean done;
        try (StandardJavaFileManager files = compiler.getStandardFileManager(found, null, null)) {
            List<String> options = List.of("-d", directory.toString(), "-Xlint:all");
            done = compiler.getTask(out, files, found, options, null, List.of(file)).call();
        }
        for (Diagnostic<?> diagnostic : found.getDiagnostics()) {
            System.out.println(diagnostic.getKind() + " " + diagnostic.getLineNumber() + ":"
                    + diagnostic.getColumnNumber() + " " + diagnostic.getCode() + " " + diagnostic.getMessage(null));
        }
        System.out.print(out);
        return done;
    }
}
