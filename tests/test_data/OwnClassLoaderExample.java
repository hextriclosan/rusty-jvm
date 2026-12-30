package samples.loader.ownclassloader;

import java.io.IOException;
import java.io.InputStream;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.reflect.Method;
import java.lang.reflect.RecordComponent;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.TreeSet;
import java.util.function.Function;
import java.util.stream.Stream;

/**
 * A program that a class loader of its own loads, as a launcher in a JAR does it: the classes of
 * the program are where the class path does not lead. Each class that one of them names, in its
 * code, as its superclass or in the signature of a member, comes from that loader.
 */
public class OwnClassLoaderExample {
    private static final String PACKAGE = "moved.loader.ownclassloader.";

    public static void main(String[] args) throws Exception {
        Path directory = Files.createTempDirectory("classes");
        copyOfTheProgram(directory);

        // nothing above it finds the classes of the program: the platform class loader is its parent
        URL[] urls = {directory.toUri().toURL()};
        URLClassLoader loader = new URLClassLoader("own", urls, ClassLoader.getPlatformClassLoader());
        Class<?> program = Class.forName(PACKAGE + "OwnProgram", true, loader);
        System.out.println(program.getClassLoader().getName() + " loaded " + program.getSimpleName());
        System.out.println("module of the loader: "
                + (program.getModule() == loader.getUnnamedModule()));
        System.out.println("module of this class: "
                + (OwnClassLoaderExample.class.getModule()
                        == ClassLoader.getSystemClassLoader().getUnnamedModule()));

        Method main = program.getMethod("main", String[].class);
        main.setAccessible(true);
        Thread thread = new Thread(() -> {
            try {
                main.invoke(null, (Object) new String[] {"argument"});
            } catch (ReflectiveOperationException e) {
                e.printStackTrace(System.out);
            }
        }, "program");
        thread.setContextClassLoader(loader);
        thread.start();
        thread.join();

        signatures(loader);
        missing();
    }

    /** The class files of the program below, in a package that the class path does not have. */
    private static void copyOfTheProgram(Path directory) throws IOException {
        Path target = directory.resolve("moved/loader/ownclassloader");
        Files.createDirectories(target);
        for (String name : List.of("OwnProgram", "OwnBase", "OwnGreeter", "OwnPolite", "OwnPart",
                "OwnPoint", "OwnTrouble", "OwnLazy", "OwnColor", "OwnBootstrap")) {
            String resource = name + ".class";
            try (InputStream in = OwnClassLoaderExample.class.getResourceAsStream(resource)) {
                Files.write(target.resolve(name + ".class"), Renamed.of(in.readAllBytes()));
            }
        }
    }

    /** What reflection from outside tells of a class: its types come from the loader too. */
    private static void signatures(ClassLoader loader) throws Exception {
        System.out.println("-- signatures");
        Class<?> point = Class.forName(PACKAGE + "OwnPoint", false, loader);
        for (RecordComponent component : point.getRecordComponents()) {
            System.out.println(component.getName() + ": " + component.getType().getSimpleName());
        }
        Class<?> lazy = Class.forName(PACKAGE + "OwnLazy", false, loader);
        Set<String> methods = new TreeSet<>();
        for (Method method : lazy.getDeclaredMethods()) {
            methods.add(method.getReturnType().getSimpleName() + " " + method.getName()
                    + " " + List.of(method.getParameterTypes()).size()
                    + " " + (method.getReturnType().getClassLoader() == loader));
        }
        methods.forEach(System.out::println);
    }

    private static void missing() {
        System.out.println("-- by loaders that do not have the class");
        String here = OwnClassLoaderExample.class.getName();
        find(PACKAGE + "OwnProgram", ClassLoader.getSystemClassLoader());
        find(PACKAGE + "OwnProgram", ClassLoader.getPlatformClassLoader());
        find(here, ClassLoader.getPlatformClassLoader());
        find(here, null);
        find("[L" + here + ";", null);
        find("java.util.ArrayList", null);
    }

    private static void find(String name, ClassLoader loader) {
        try {
            System.out.println(Class.forName(name, false, loader));
        } catch (ClassNotFoundException e) {
            System.out.println("not found: " + e.getMessage());
        }
    }

    /** Moves a class file to the other package, by the names in its constant pool. */
    private static class Renamed {
        private static final String OLD = "samples/loader/ownclassloader/";
        private static final String NEW = "moved/loader/ownclassloader/";

        static byte[] of(byte[] classFile) throws IOException {
            var in = new java.io.DataInputStream(new java.io.ByteArrayInputStream(classFile));
            var bytes = new java.io.ByteArrayOutputStream();
            var out = new java.io.DataOutputStream(bytes);
            out.writeInt(in.readInt());
            out.writeInt(in.readInt());
            int count = in.readUnsignedShort();
            out.writeShort(count);
            for (int i = 1; i < count; i++) {
                int tag = in.readUnsignedByte();
                out.writeByte(tag);
                switch (tag) {
                    case 1 -> out.writeUTF(in.readUTF().replace(OLD, NEW));
                    case 3, 4, 9, 10, 11, 12, 17, 18 -> out.writeInt(in.readInt());
                    case 5, 6 -> {
                        out.writeLong(in.readLong());
                        i++;
                    }
                    case 15 -> {
                        out.writeByte(in.readUnsignedByte());
                        out.writeShort(in.readUnsignedShort());
                    }
                    default -> out.writeShort(in.readUnsignedShort());
                }
            }
            in.transferTo(out);
            return bytes.toByteArray();
        }
    }
}

// ---- the program

interface OwnGreeter {
    default String greet(String name) {
        return "hello " + name + " from " + getClass().getSimpleName();
    }
}

class OwnBase {
    static final List<String> LOG = new ArrayList<>();

    static {
        LOG.add("base is there");
    }

    String kind() {
        return "base";
    }
}

class OwnPolite extends OwnBase implements OwnGreeter {
    @Override
    String kind() {
        return "polite, not " + super.kind();
    }
}

record OwnPart(int number) {
}

record OwnPoint(OwnPart x, OwnPart[] all) {
}

enum OwnColor {
    RED, GREEN
}

class OwnTrouble extends RuntimeException {
    OwnTrouble(String message) {
        super(message);
    }
}

class OwnLazy {
    static OwnPoint made() {
        return new OwnPoint(new OwnPart(1), new OwnPart[] {new OwnPart(2)});
    }

    static OwnPart partOf(OwnPoint point, OwnColor color) {
        return color == OwnColor.RED ? point.x() : point.all()[0];
    }
}

class OwnBootstrap {
    static Object twice(OwnPart part) {
        return new OwnPart(part.number() * 2);
    }
}

class OwnProgram {
    public static void main(String[] args) throws Throwable {
        System.out.println("running with " + String.join(",", args) + " in "
                + Thread.currentThread().getName());
        OwnGreeter greeter = new OwnPolite();
        System.out.println(greeter.greet("you"));
        System.out.println(((OwnPolite) greeter).kind() + ", " + OwnBase.LOG);

        // arrays, records, an enum in a switch and a class that is a constant
        Object[] parts = {new OwnPart(3), new OwnPart[2][3], OwnColor.GREEN, OwnLazy.class};
        for (Object part : parts) {
            System.out.println(switch (part) {
                case OwnPart(int number) when number == 3 -> "three";
                case OwnPart[][] many -> many.length + " by " + many[0].length;
                case OwnColor color -> color.name() + color.ordinal();
                case Class<?> type -> type.getClassLoader().getName();
                default -> "something else";
            });
        }

        // a lambda and a reference to a method, with types of the program
        Function<OwnPoint, OwnPart> first = OwnPoint::x;
        System.out.println(Stream.of(OwnLazy.made(), OwnLazy.made()).map(first)
                .map(part -> new OwnPart(part.number() + 10)).toList());
        System.out.println(OwnLazy.partOf(OwnLazy.made(), OwnColor.GREEN));

        // a method handle whose type names a class of the program
        var twice = MethodHandles.lookup().findStatic(OwnBootstrap.class, "twice",
                MethodType.methodType(Object.class, OwnPart.class));
        System.out.println(twice.invoke(new OwnPart(21)));

        try {
            throw new OwnTrouble("caught");
        } catch (OwnTrouble e) {
            System.out.println(e.getMessage() + ", " + e.getClass().getClassLoader().getName());
        }
        System.out.println("by its name: "
                + (Class.forName(OwnLazy.class.getName()) == OwnLazy.class));
    }
}
