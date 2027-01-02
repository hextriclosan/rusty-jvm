package samples.javacore.management;

import com.sun.management.HotSpotDiagnosticMXBean;
import java.io.BufferedInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.lang.management.ManagementFactory;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * Dumps the heap to a file and reads it, as a tool for such files does: the objects of this program
 * with their fields, and whether everything that the file refers to is in it.
 */
public class HeapDumpExample {
    static class Base {
        long wide = 0x0102030405060708L;
        String name = "first";
    }

    static class Sample extends Base {
        static int count = 42;
        static Sample instance;
        static final double RATIO = 1.5;
        boolean yes = true;
        byte small = -3;
        char letter = 'é';
        short number = -1234;
        int whole = 123456789;
        float half = 0.5f;
        double precise = -2.25;
        // hides the one of the class above
        String name = "second";
        int[] numbers = {1, -2, 3};
        Object[] others = {this, null, "third"};
        long[][] nested = {{1L << 40}, {}};
    }

    static class Garbage {
    }

    public static void main(String[] args) throws Exception {
        Sample.instance = new Sample();
        Object held = new Base();
        new Garbage();

        HotSpotDiagnosticMXBean bean = ManagementFactory.getPlatformMXBean(HotSpotDiagnosticMXBean.class);
        Path directory = Files.createTempDirectory("heap");
        Path file = directory.resolve("dump.hprof");
        try {
            bean.dumpHeap(file.toString(), true);
            new Dump(file).tell();
            refused(() -> bean.dumpHeap(file.toString(), true));
            refused(() -> bean.dumpHeap(directory.resolve("dump.txt").toString(), true));
            refused(() -> bean.dumpHeap(null, true));
        } finally {
            Files.deleteIfExists(file);
            Files.deleteIfExists(directory);
        }
        System.out.println(held != null);
    }

    interface Action {
        void run() throws Exception;
    }

    private static void refused(Action action) {
        try {
            action.run();
            System.out.println("done");
        } catch (Exception e) {
            // the message of the system differs on Windows
            System.out.println(e.getClass().getName());
        }
    }

    /** A file of the format HPROF. */
    private static class Dump {
        record Field(String name, int type, Object value) {
        }

        record ClassDump(long above, int size, List<Field> statics, List<Field> fields) {
        }

        record Instance(long of, byte[] values) {
        }

        record Elements(long of, int type, Object[] values) {
        }

        private final Map<Long, String> names = new HashMap<>();
        private final Map<Long, String> classNames = new HashMap<>();
        private final Map<Long, ClassDump> classes = new HashMap<>();
        private final Map<Long, Instance> instances = new HashMap<>();
        private final Map<Long, Elements> arrays = new HashMap<>();
        private final Set<Long> roots = new HashSet<>();
        private final Set<Integer> traces = new HashSet<>();
        private final List<Integer> tracesOfThreads = new ArrayList<>();
        private final Map<Long, String> frames = new HashMap<>();
        private final Map<Integer, List<String>> framesOfTraces = new HashMap<>();
        private DataInputStream in;
        private int idBytes;
        private long left;

        Dump(Path file) throws IOException {
            try (DataInputStream input = new DataInputStream(new BufferedInputStream(Files.newInputStream(file)))) {
                in = input;
                left = Long.MAX_VALUE;
                StringBuilder header = new StringBuilder();
                for (int c = u1(); c != 0; c = u1()) {
                    header.append((char) c);
                }
                System.out.println(header);
                idBytes = i4();
                long time = i8();
                System.out.println("of today: " + (Math.abs(System.currentTimeMillis() - time) < 86_400_000));
                int tag;
                do {
                    left = Long.MAX_VALUE;
                    tag = u1();
                    i4();
                    left = Integer.toUnsignedLong(i4());
                    record(tag);
                    if (left != 0) {
                        throw new IOException(left + " bytes too many in a record of the tag " + tag);
                    }
                } while (tag != 0x2c);
                left = Long.MAX_VALUE;
                System.out.println("ends: " + (in.read() < 0));
            }
        }

        private void record(int tag) throws IOException {
            switch (tag) {
                case 0x01 -> {
                    long id = id();
                    names.put(id, new String(bytes((int) left), StandardCharsets.UTF_8));
                }
                case 0x02 -> {
                    i4();
                    long id = id();
                    i4();
                    classNames.put(id, name(id()));
                }
                case 0x04 -> {
                    long id = id();
                    String method = name(id());
                    name(id());
                    id();
                    i4();
                    i4();
                    frames.put(id, method);
                }
                case 0x05 -> {
                    int trace = i4();
                    traces.add(trace);
                    i4();
                    List<String> of = new ArrayList<>();
                    for (int i = i4(); i > 0; i--) {
                        of.add(frames.get(id()));
                    }
                    framesOfTraces.put(trace, of);
                }
                case 0x1c, 0x0c -> {
                    while (left > 0) {
                        part(u1());
                    }
                }
                default -> bytes((int) left);
            }
        }

        private void part(int tag) throws IOException {
            switch (tag) {
                case 0xff, 0x05 -> roots.add(id());
                case 0x01 -> {
                    roots.add(id());
                    id();
                }
                case 0x02, 0x03 -> {
                    roots.add(id());
                    i4();
                    i4();
                }
                case 0x04, 0x06 -> {
                    roots.add(id());
                    i4();
                }
                case 0x07 -> roots.add(id());
                case 0x08 -> {
                    roots.add(id());
                    i4();
                    tracesOfThreads.add(i4());
                }
                case 0x20 -> classDump();
                case 0x21 -> {
                    long id = id();
                    i4();
                    instances.put(id, new Instance(id(), bytes(i4())));
                }
                case 0x22 -> {
                    long id = id();
                    i4();
                    Object[] values = new Object[i4()];
                    long of = id();
                    for (int i = 0; i < values.length; i++) {
                        values[i] = id();
                    }
                    arrays.put(id, new Elements(of, 2, values));
                }
                case 0x23 -> {
                    long id = id();
                    i4();
                    Object[] values = new Object[i4()];
                    int type = u1();
                    for (int i = 0; i < values.length; i++) {
                        values[i] = value(type);
                    }
                    arrays.put(id, new Elements(0, type, values));
                }
                default -> throw new IOException("the tag " + tag + " in a segment");
            }
        }

        private void classDump() throws IOException {
            long id = id();
            i4();
            long above = id();
            for (int i = 0; i < 5; i++) {
                id();
            }
            int size = i4();
            for (int i = u2(); i > 0; i--) {
                u2();
                value(u1());
            }
            List<Field> statics = new ArrayList<>();
            for (int i = u2(); i > 0; i--) {
                String name = name(id());
                int type = u1();
                statics.add(new Field(name, type, value(type)));
            }
            List<Field> fields = new ArrayList<>();
            for (int i = u2(); i > 0; i--) {
                fields.add(new Field(name(id()), u1(), null));
            }
            classes.put(id, new ClassDump(above, size, statics, fields));
        }

        void tell() {
            System.out.println("-- the whole");
            int unknown = 0;
            for (Map.Entry<Long, Instance> entry : instances.entrySet()) {
                for (Field field : fieldsOf(entry.getValue())) {
                    unknown += field.type() == 2 && !isThere((Long) field.value()) ? 1 : 0;
                }
            }
            for (Elements array : arrays.values()) {
                if (array.type() == 2) {
                    unknown += classNames.containsKey(array.of()) ? 0 : 1;
                    for (Object value : array.values()) {
                        unknown += isThere((Long) value) ? 0 : 1;
                    }
                }
            }
            for (ClassDump of : classes.values()) {
                for (Field field : of.statics()) {
                    unknown += field.type() == 2 && !isThere((Long) field.value()) ? 1 : 0;
                }
                unknown += of.above() == 0 || classes.containsKey(of.above()) ? 0 : 1;
            }
            for (long root : roots) {
                unknown += isThere(root) ? 0 : 1;
            }
            // HotSpot leaves the classes of some arrays out
            boolean isHotSpot = System.getProperty("java.vm.name").contains("Server VM");
            System.out.println("refers to what is not there: " + (!isHotSpot && unknown > 0 ? unknown : "nothing"));
            System.out.println("classes: " + classNames.keySet().equals(classes.keySet()));
            System.out.println("threads: " + (!tracesOfThreads.isEmpty() && traces.containsAll(tracesOfThreads)));
            boolean main = framesOfTraces.values().stream().anyMatch(of ->
                    of.contains("dumpHeap0") && of.get(of.size() - 1).equals("main"));
            System.out.println("the stack of main: " + main);

            System.out.println("-- the classes of the program");
            String prefix = HeapDumpExample.class.getName().replace('.', '/') + "$";
            for (String name : List.of("Base", "Sample", "Garbage")) {
                long id = idOf(prefix + name);
                long count = instances.values().stream().filter(instance -> instance.of() == id).count();
                System.out.println(name + ": " + count);
                for (Field field : classes.get(id).statics()) {
                    if (!field.name().startsWith("<")) {
                        System.out.println("  static " + field.name() + " = " + tell(field));
                    }
                }
            }
            long sample = idOf(prefix + "Sample");
            for (Instance instance : instances.values()) {
                if (instance.of() == sample) {
                    for (Field field : fieldsOf(instance)) {
                        System.out.println("  " + field.name() + " = " + tell(field));
                    }
                }
            }
        }

        private String tell(Field field) {
            if (field.value() instanceof Character letter) {
                // by its number: the output has the encoding of the system
                return Integer.toHexString(letter);
            }
            return field.type() == 2 ? tell((Long) field.value()) : field.value().toString();
        }

        /** What is at a reference: a string by its text, an array by its elements. */
        private String tell(long id) {
            if (id == 0) {
                return "null";
            }
            Elements array = arrays.get(id);
            if (array != null) {
                return Arrays.stream(array.values())
                        .map(value -> value instanceof Long reference && array.type() == 2
                                ? tell(reference)
                                : value.toString())
                        .toList()
                        .toString();
            }
            Instance instance = instances.get(id);
            String name = classNames.get(instance.of());
            if (!name.equals("java/lang/String")) {
                return name.substring(name.lastIndexOf('$') + 1);
            }
            for (Field field : fieldsOf(instance)) {
                if (field.name().equals("value")) {
                    StringBuilder text = new StringBuilder("\"");
                    for (Object value : arrays.get((Long) field.value()).values()) {
                        text.append((char) (((Byte) value) & 0xff));
                    }
                    return text.append('"').toString();
                }
            }
            return "?";
        }

        private boolean isThere(long id) {
            return id == 0 || instances.containsKey(id) || arrays.containsKey(id) || classes.containsKey(id);
        }

        private long idOf(String className) {
            return classNames.entrySet().stream()
                    .filter(entry -> entry.getValue().equals(className))
                    .findFirst()
                    .orElseThrow()
                    .getKey();
        }

        /** The fields of an instance, in the order of the classes from its own one up. */
        private List<Field> fieldsOf(Instance instance) {
            List<Field> all = new ArrayList<>();
            DataInputStream before = in;
            in = new DataInputStream(new java.io.ByteArrayInputStream(instance.values()));
            left = instance.values().length;
            try {
                for (long id = instance.of(); id != 0; id = classes.get(id).above()) {
                    List<Field> own = new ArrayList<>();
                    for (Field field : classes.get(id).fields()) {
                        own.add(new Field(field.name(), field.type(), value(field.type())));
                    }
                    // a VM has the fields of a class in an order of its own
                    own.sort(java.util.Comparator.comparing(Field::name));
                    all.addAll(own);
                }
                if (left != 0) {
                    throw new IOException(left + " bytes of no field in " + classNames.get(instance.of()));
                }
            } catch (IOException e) {
                throw new AssertionError(e);
            } finally {
                in = before;
            }
            return all;
        }

        private Object value(int type) throws IOException {
            return switch (type) {
                case 2 -> id();
                case 4 -> u1() != 0;
                case 5 -> (char) u2();
                case 6 -> Float.intBitsToFloat(i4());
                case 7 -> Double.longBitsToDouble(i8());
                case 8 -> (byte) u1();
                case 9 -> (short) u2();
                case 10 -> i4();
                case 11 -> i8();
                default -> throw new IOException("the type " + type);
            };
        }

        private String name(long id) throws IOException {
            String name = names.get(id);
            if (name == null) {
                throw new IOException("no name " + id);
            }
            return name;
        }

        private void take(int bytes) throws IOException {
            left -= bytes;
            if (left < 0) {
                throw new IOException("a record is too short");
            }
        }

        private int u1() throws IOException {
            take(1);
            return in.readUnsignedByte();
        }

        private int u2() throws IOException {
            take(2);
            return in.readUnsignedShort();
        }

        private int i4() throws IOException {
            take(4);
            return in.readInt();
        }

        private long i8() throws IOException {
            take(8);
            return in.readLong();
        }

        private long id() throws IOException {
            return idBytes == 4 ? Integer.toUnsignedLong(i4()) : i8();
        }

        private byte[] bytes(int count) throws IOException {
            take(count);
            byte[] bytes = new byte[count];
            in.readFully(bytes);
            return bytes;
        }
    }
}
