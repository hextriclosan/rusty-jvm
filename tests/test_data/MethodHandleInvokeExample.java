package samples.methodhandles.invoke;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.WrongMethodTypeException;
import java.util.Arrays;
import java.util.List;

/**
 * {@code MethodHandle.invoke}: a call whose types are those of the handle goes as
 * {@code invokeExact} does. Any other call goes as if by {@code handle.asType(the types of the
 * call)}: the arguments and the result are boxed, unboxed, widened and cast, the last arguments
 * are collected for a method with a variable number of them, and a call that cannot be converted
 * is refused.
 */
public class MethodHandleInvokeExample {
    static int twice(int x) {
        return 2 * x;
    }

    static long sum(long a, long b) {
        return a + b;
    }

    static double half(double x) {
        return x / 2;
    }

    static String describe(Object value) {
        return value == null ? "null" : value.getClass().getSimpleName() + " " + value;
    }

    static String join(String separator, Object... parts) {
        StringBuilder joined = new StringBuilder("[");
        for (int i = 0; i < parts.length; i++) {
            joined.append(i == 0 ? "" : separator).append(parts[i]);
        }
        return joined.append("]").toString();
    }

    static int count(int... numbers) {
        return numbers.length;
    }

    static void note(String text) {
        noted = text;
    }

    static String noted;

    int field = 5;

    String greet(String name) {
        return "hello " + name;
    }

    public static void main(String[] args) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        exact(lookup);
        boxes(lookup);
        widerAndCast(lookup);
        results(lookup);
        collected(lookup);
        oneSite(lookup);
        refused(lookup);
        withArguments(lookup);
        exactly(lookup);
    }

    // The types of the call are those of the handle: nothing is converted.
    private static void exact(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle twice = lookup.findStatic(MethodHandleInvokeExample.class, "twice", MethodType.methodType(int.class, int.class));
        MethodHandle greet = lookup.findVirtual(MethodHandleInvokeExample.class, "greet", MethodType.methodType(String.class, String.class));
        MethodHandle made = lookup.findConstructor(MethodHandleInvokeExample.class, MethodType.methodType(void.class));
        MethodHandle field = lookup.findGetter(MethodHandleInvokeExample.class, "field", int.class);
        MethodHandleInvokeExample example = (MethodHandleInvokeExample) made.invoke();
        System.out.println("exact: " + (int) twice.invoke(21) + ", " + (String) greet.invoke(example, "there")
                + ", " + (int) field.invoke(example));
    }

    // A box for a primitive, and a primitive for a box.
    private static void boxes(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle twice = lookup.findStatic(MethodHandleInvokeExample.class, "twice", MethodType.methodType(int.class, int.class));
        Integer boxed = 4;
        int fromBox = (int) twice.invoke(boxed);
        Integer toBox = (Integer) twice.invoke(5);
        Object asObject = twice.invoke((Object) 6);
        Number asNumber = (Number) twice.invoke(boxed);
        System.out.println("boxes: " + fromBox + " " + toBox + " " + describe(asObject) + " " + describe(asNumber));

        MethodHandle describe = lookup.findStatic(MethodHandleInvokeExample.class, "describe", MethodType.methodType(String.class, Object.class));
        System.out.println("  into an Object: " + (String) describe.invoke(7) + ", " + (String) describe.invoke(8L)
                + ", " + (String) describe.invoke('c') + ", " + (String) describe.invoke(1.5f) + ", " + (String) describe.invoke(true)
                + ", " + (String) describe.invoke("text") + ", " + (String) describe.invoke((Object) null));
    }

    // A narrower primitive for a wider one, and an object that is cast as the call goes.
    private static void widerAndCast(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle sum = lookup.findStatic(MethodHandleInvokeExample.class, "sum", MethodType.methodType(long.class, long.class, long.class));
        long ofInts = (long) sum.invoke(3, 4);
        long mixed = (long) sum.invoke((byte) 1, 'a');
        long ofBoxes = (long) sum.invoke(Integer.valueOf(10), Long.valueOf(20));
        MethodHandle half = lookup.findStatic(MethodHandleInvokeExample.class, "half", MethodType.methodType(double.class, double.class));
        double ofAnInt = (double) half.invoke(9);
        double ofALong = (double) half.invoke(Long.MAX_VALUE);
        double ofAFloat = (double) half.invoke(0.5f);
        System.out.println("wider: " + ofInts + " " + mixed + " " + ofBoxes + " " + ofAnInt + " " + ofALong + " " + ofAFloat);

        MethodHandle greet = lookup.findVirtual(MethodHandleInvokeExample.class, "greet", MethodType.methodType(String.class, String.class));
        Object example = new MethodHandleInvokeExample();
        Object name = "cast";
        System.out.println("cast: " + (String) greet.invoke(example, name) + ", " + (CharSequence) greet.invoke(example, name));
        try {
            Object notAName = 17;
            System.out.println("  no exception: " + (String) greet.invoke(example, notAName));
        } catch (ClassCastException e) {
            System.out.println("  an Integer for a String: ClassCastException");
        }
        try {
            Object nothing = null;
            int result = (int) lookup.findStatic(MethodHandleInvokeExample.class, "twice", MethodType.methodType(int.class, int.class))
                    .invoke(nothing);
            System.out.println("  no exception: " + result);
        } catch (NullPointerException e) {
            System.out.println("  null for an int: NullPointerException");
        }
    }

    // A result that the call drops, and one that it has where the method has none.
    private static void results(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle twice = lookup.findStatic(MethodHandleInvokeExample.class, "twice", MethodType.methodType(int.class, int.class));
        twice.invoke(1);
        long wider = (long) twice.invoke(50);
        double widest = (double) twice.invoke(Short.valueOf((short) 7));
        MethodHandle note = lookup.findStatic(MethodHandleInvokeExample.class, "note", MethodType.methodType(void.class, String.class));
        note.invoke("first");
        Object ofVoid = note.invoke("second");
        int zero = (int) note.invoke("third");
        System.out.println("results: " + wider + " " + widest + " " + ofVoid + " " + zero + " " + noted);
    }

    // The handle of a method with a variable number of arguments collects the last ones.
    private static void collected(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle join = lookup.findStatic(MethodHandleInvokeExample.class, "join", MethodType.methodType(String.class, String.class, Object[].class));
        System.out.println("collected: " + (String) join.invoke("-", "a", "b", "c") + " " + (String) join.invoke("-")
                + " " + (String) join.invoke("+", "one") + " " + (String) join.invoke(", ", 1, 2.5, 'c', null, true));
        // an array for the last argument goes as it is
        System.out.println("  an array: " + (String) join.invoke("|", new Object[]{"x", "y"})
                + " " + (String) join.invoke("|", (Object) "single") + " " + (String) join.invoke("|", (Object[]) new String[]{"p", "q"})
                + " " + (String) join.invoke("|", new String[]{"r"}));

        MethodHandle count = lookup.findStatic(MethodHandleInvokeExample.class, "count", MethodType.methodType(int.class, int[].class));
        System.out.println("  of ints: " + (int) count.invoke() + " " + (int) count.invoke(1) + " " + (int) count.invoke(1, 2, 3)
                + " " + (int) count.invoke(new int[5]) + " " + (int) count.invoke((short) 1, 'x', (byte) 3, 4));

        MethodHandle asList = lookup.findStatic(Arrays.class, "asList", MethodType.methodType(List.class, Object[].class));
        System.out.println("  Arrays.asList: " + (List<?>) asList.invoke() + " " + (List<?>) asList.invoke("one")
                + " " + (List<?>) asList.invoke(1, 2, 3) + " " + asList.isVarargsCollector());

        // a handle that collects no more
        MethodHandle fixed = join.asFixedArity();
        System.out.println("  of a fixed number: " + (String) fixed.invoke("/", new Object[]{"m", "n"}) + " " + fixed.isVarargsCollector());
        try {
            System.out.println("  no exception: " + (String) fixed.invoke("/", "m", "n"));
        } catch (WrongMethodTypeException e) {
            System.out.println("  three for two: " + e.getMessage());
        }
    }

    // One place in the code that calls handles of several types, one after the other, twice.
    private static void oneSite(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle[] handles = {
                lookup.findStatic(MethodHandleInvokeExample.class, "describe", MethodType.methodType(String.class, Object.class)),
                lookup.findStatic(MethodHandleInvokeExample.class, "twice", MethodType.methodType(int.class, int.class)),
                lookup.findStatic(MethodHandleInvokeExample.class, "half", MethodType.methodType(double.class, double.class)),
                lookup.findStatic(MethodHandleInvokeExample.class, "join", MethodType.methodType(String.class, String.class, Object[].class))
                        .bindTo("~").asVarargsCollector(Object[].class),
                lookup.findStatic(MethodHandleInvokeExample.class, "count", MethodType.methodType(int.class, int[].class)),
        };
        StringBuilder results = new StringBuilder();
        for (int round = 0; round < 2; round++) {
            for (MethodHandle handle : handles) {
                Object result = handle.invoke((Object) (10 + round));
                results.append(result).append("; ");
            }
        }
        System.out.println("one place: " + results.toString().trim());
    }

    // Calls that cannot be converted to the types of the handle.
    private static void refused(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle twice = lookup.findStatic(MethodHandleInvokeExample.class, "twice", MethodType.methodType(int.class, int.class));
        MethodHandle sum = lookup.findStatic(MethodHandleInvokeExample.class, "sum", MethodType.methodType(long.class, long.class, long.class));
        try {
            System.out.println("no exception: " + (Object) twice.invoke(1, 2));
        } catch (WrongMethodTypeException e) {
            System.out.println("refused, two for one: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (Object) twice.invoke());
        } catch (WrongMethodTypeException e) {
            System.out.println("refused, none for one: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (Object) twice.invoke(5L));
        } catch (WrongMethodTypeException e) {
            System.out.println("refused, a long for an int: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (int) sum.invoke(1, 2));
        } catch (WrongMethodTypeException e) {
            System.out.println("refused, an int of a long: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (Object) twice.invoke("text"));
        } catch (WrongMethodTypeException e) {
            System.out.println("refused, a String for an int: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (String) twice.invoke(3));
        } catch (WrongMethodTypeException e) {
            System.out.println("refused, a String of an int: " + e.getMessage());
        }
        try {
            MethodHandle none = null;
            System.out.println("no exception: " + (Object) none.invoke(3));
        } catch (NullPointerException e) {
            System.out.println("refused, no handle: NullPointerException");
        }
        // and after them the handle is called as before
        System.out.println("and then: " + (int) twice.invoke(8) + " " + (Integer) twice.invoke(Integer.valueOf(9)));
    }

    // invokeExact takes a call that is written with the types of the handle, and no other.
    private static void exactly(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle twice = lookup.findStatic(MethodHandleInvokeExample.class, "twice", MethodType.methodType(int.class, int.class));
        MethodHandle join = lookup.findStatic(MethodHandleInvokeExample.class, "join", MethodType.methodType(String.class, String.class, Object[].class));
        try {
            Integer boxed = 4;
            System.out.println("no exception: " + (int) twice.invokeExact(boxed));
        } catch (WrongMethodTypeException e) {
            System.out.println("exactly, a box for an int: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (long) twice.invokeExact(5));
        } catch (WrongMethodTypeException e) {
            System.out.println("exactly, a long of an int: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (Object) twice.invokeExact(5));
        } catch (WrongMethodTypeException e) {
            System.out.println("exactly, an Object of an int: " + e.getMessage());
        }
        try {
            twice.invokeExact(5);
            System.out.println("no exception");
        } catch (WrongMethodTypeException e) {
            System.out.println("exactly, nothing of an int: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (int) twice.invokeExact(5, 6));
        } catch (WrongMethodTypeException e) {
            System.out.println("exactly, two for one: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (String) join.invokeExact("-", "a", "b"));
        } catch (WrongMethodTypeException e) {
            System.out.println("exactly, three for two: " + e.getMessage());
        }
        try {
            System.out.println("no exception: " + (String) join.invokeExact("-", new String[]{"a"}));
        } catch (WrongMethodTypeException e) {
            System.out.println("exactly, a String[] for an Object[]: " + e.getMessage());
        }
        // one place, with a handle of the right types and one of others
        MethodHandle half = lookup.findStatic(MethodHandleInvokeExample.class, "half", MethodType.methodType(double.class, double.class));
        StringBuilder results = new StringBuilder();
        for (MethodHandle handle : new MethodHandle[]{twice, half, twice, half}) {
            try {
                results.append((int) handle.invokeExact(21)).append(' ');
            } catch (WrongMethodTypeException e) {
                results.append("refused ");
            }
        }
        System.out.println("exactly, one place: " + results.toString().trim());
        System.out.println("exactly: " + (int) twice.invokeExact(5) + " " + (String) join.invokeExact("-", new Object[]{"a", "b"}));
    }

    // invokeWithArguments converts in the same way, in Java code of the JDK, with every type an
    // Object.
    private static void withArguments(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle sum = lookup.findStatic(MethodHandleInvokeExample.class, "sum", MethodType.methodType(long.class, long.class, long.class));
        MethodHandle join = lookup.findStatic(MethodHandleInvokeExample.class, "join", MethodType.methodType(String.class, String.class, Object[].class));
        MethodHandle greet = lookup.findVirtual(MethodHandleInvokeExample.class, "greet", MethodType.methodType(String.class, String.class));
        System.out.println("with arguments: " + sum.invokeWithArguments(30, 12L) + " " + join.invokeWithArguments("_", "u", "v", 3)
                + " " + greet.invokeWithArguments(new MethodHandleInvokeExample(), "list")
                + " " + join.invokeWithArguments(List.of(":", "w", "x")));
    }
}
