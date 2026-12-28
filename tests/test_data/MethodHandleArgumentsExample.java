package samples.reflection.methodhandlearguments;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.VarHandle;

/**
 * Calls through method handles with arguments of every kind: references among ints, longs,
 * floats and doubles. A call of a handle is written with the types of its arguments, and the VM
 * goes by them to tell which arguments are objects: these it holds while the call gets to its
 * method. The objects here are made for the call and nothing else has them, and the heap is
 * collected before the method takes them.
 */
public class MethodHandleArgumentsExample {
    static class Late {
        static {
            // the first call gets here with its arguments on their way
            byte[][] garbage = new byte[64][];
            for (int i = 0; i < garbage.length; i++) {
                garbage[i] = new byte[4096];
            }
            System.gc();
            System.out.println("Late is initialized, after a collection");
        }

        static String join(StringBuilder first, int second, long third, Object fourth,
                double fifth, int[] sixth, float seventh, String eighth) {
            return first.append(' ').append(second).append(' ').append(third).append(' ')
                    .append(fourth).append(' ').append(fifth).append(' ').append(sixth.length)
                    .append(':').append(sixth[sixth.length - 1]).append(' ').append(seventh)
                    .append(' ').append(eighth).toString();
        }
    }

    static class Box {
        Object held;
        long count;

        Box(Object held) {
            this.held = held;
        }

        String told(String before, long more, Object after) {
            System.gc();
            count += more;
            return before + held + after + count;
        }
    }

    static int plain(int value) {
        return value + 1;
    }

    static long wide(long first, double second) {
        return first + (long) second;
    }

    static String named(String name, int times) {
        System.gc();
        return name.repeat(times);
    }

    static int mixed(byte[] bytes, long shift, Object any, double scale) {
        return (int) (bytes.length * scale) + (int) (shift >> 32) + any.toString().length();
    }

    static String none() {
        return "none";
    }

    public static void main(String[] args) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        beforeTheClassIsInitialized(lookup);
        ofEveryShape(lookup);
        onAnObject(lookup);
        ofAVariable(lookup);
    }

    static void beforeTheClassIsInitialized(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle join = lookup.findStatic(Late.class, "join", MethodType.methodType(
                String.class, StringBuilder.class, int.class, long.class, Object.class,
                double.class, int[].class, float.class, String.class));
        String joined = (String) join.invokeExact(new StringBuilder("made for the call"), 7,
                1L << 40, (Object) new Box("a box"), 2.5, new int[] {1, 2, 3}, 0.5f,
                new String(new char[] {'e', 'n', 'd'}));
        System.out.println(joined.replaceAll("Box@[0-9a-f]+", "Box"));
        long sum = 0;
        for (int i = 0; i < 200; i++) {
            String again = (String) join.invokeExact(new StringBuilder("n"), i, (long) i << 33,
                    (Object) Integer.valueOf(i), i / 4.0, new int[] {i}, i * 0.5f,
                    String.valueOf(i));
            sum += again.length();
        }
        System.out.println("two hundred calls with eight arguments: " + sum);
    }

    static void ofEveryShape(MethodHandles.Lookup lookup) throws Throwable {
        Class<?> here = MethodHandleArgumentsExample.class;
        MethodHandle plain = lookup.findStatic(here, "plain",
                MethodType.methodType(int.class, int.class));
        MethodHandle wide = lookup.findStatic(here, "wide",
                MethodType.methodType(long.class, long.class, double.class));
        MethodHandle named = lookup.findStatic(here, "named",
                MethodType.methodType(String.class, String.class, int.class));
        MethodHandle mixed = lookup.findStatic(here, "mixed", MethodType.methodType(
                int.class, byte[].class, long.class, Object.class, double.class));
        MethodHandle none = lookup.findStatic(here, "none", MethodType.methodType(String.class));
        long sum = 0;
        StringBuilder names = new StringBuilder();
        for (int i = 0; i < 100; i++) {
            sum += (int) plain.invokeExact(i);
            sum += (long) wide.invokeExact((long) i << 34, i + 0.75);
            sum += (int) mixed.invokeExact(new byte[i + 1], (long) i << 32, (Object) ("x" + i),
                    1.5);
            if (i % 25 == 0) {
                // the name is made for the call, and the method collects before it reads it
                names.append((String) named.invokeExact(new String(new char[] {'a', 'b'}), 2));
                names.append((String) none.invokeExact());
            }
        }
        System.out.println("a hundred rounds of five shapes of arguments: " + sum + " " + names);
    }

    static void onAnObject(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle told = lookup.findVirtual(Box.class, "told", MethodType.methodType(
                String.class, String.class, long.class, Object.class));
        Box box = new Box("held");
        String last = "";
        for (int i = 0; i < 30; i++) {
            last = (String) told.invokeExact(box, new StringBuilder("<").toString(), 1L << 33,
                    (Object) new StringBuilder(">"));
        }
        MethodHandle bound = told.bindTo(new Box("bound"));
        String ofBound = (String) bound.invokeExact(new StringBuilder("[").toString(), 5L,
                (Object) new StringBuilder("]"));
        System.out.println("on an object, with a collection in the method: " + last + " "
                + ofBound);
    }

    static void ofAVariable(MethodHandles.Lookup lookup) throws Throwable {
        VarHandle held = lookup.findVarHandle(Box.class, "held", Object.class);
        VarHandle count = lookup.findVarHandle(Box.class, "count", long.class);
        Box box = new Box(null);
        for (int i = 0; i < 50; i++) {
            held.set(box, (Object) new StringBuilder("v").append(i));
            count.set(box, (long) count.get(box) + (1L << 35));
            System.gc();
        }
        boolean swapped = count.compareAndSet(box, 50L << 35, 7L);
        System.out.println("a variable set by its handle fifty times: " + held.get(box) + " "
                + swapped + " " + box.count);
    }
}
