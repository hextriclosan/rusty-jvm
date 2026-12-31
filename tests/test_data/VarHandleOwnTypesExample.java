package samples.reflection.varhandle;

import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;

/** Accesses through a {@code VarHandle} that are written with the types of the handle. */
public class VarHandleOwnTypesExample {
    int count;
    long total;
    double ratio;
    byte small;
    boolean flag;
    String name;
    final int fixed = 7;
    static long shared;

    static class Lazy {
        static {
            System.out.println("Lazy is initialized");
        }

        static int value = 40;
    }

    static final VarHandle COUNT;
    static final VarHandle TOTAL;
    static final VarHandle RATIO;
    static final VarHandle SMALL;
    static final VarHandle FLAG;
    static final VarHandle NAME;
    static final VarHandle FIXED;
    static final VarHandle SHARED;
    static final VarHandle LAZY;
    static final VarHandle LONGS = MethodHandles.arrayElementVarHandle(long[].class);
    static final VarHandle STRINGS = MethodHandles.arrayElementVarHandle(String[].class);

    static {
        try {
            MethodHandles.Lookup lookup = MethodHandles.lookup();
            Class<?> here = VarHandleOwnTypesExample.class;
            COUNT = lookup.findVarHandle(here, "count", int.class);
            TOTAL = lookup.findVarHandle(here, "total", long.class);
            RATIO = lookup.findVarHandle(here, "ratio", double.class);
            SMALL = lookup.findVarHandle(here, "small", byte.class);
            FLAG = lookup.findVarHandle(here, "flag", boolean.class);
            NAME = lookup.findVarHandle(here, "name", String.class);
            FIXED = lookup.findVarHandle(here, "fixed", int.class);
            SHARED = lookup.findStaticVarHandle(here, "shared", long.class);
            LAZY = lookup.findStaticVarHandle(Lazy.class, "value", int.class);
        } catch (ReflectiveOperationException e) {
            throw new ExceptionInInitializerError(e);
        }
    }

    public static void main(String[] args) {
        VarHandleOwnTypesExample object = new VarHandleOwnTypesExample();
        fields(object);
        statics();
        arrays();
        exceptions(object);
        inALoop(object);
    }

    private static void fields(VarHandleOwnTypesExample object) {
        COUNT.set(object, 5);
        boolean swapped = COUNT.compareAndSet(object, 5, 6);
        boolean refused = COUNT.compareAndSet(object, 5, 7);
        int before = (int) COUNT.getAndAdd(object, 10);
        System.out.println(swapped + " " + refused + " " + before + " " + (int) COUNT.getVolatile(object));

        TOTAL.setVolatile(object, 0x1_0000_0002L);
        long added = (long) TOTAL.getAndAdd(object, -3L);
        long exchanged = (long) TOTAL.compareAndExchange(object, 0xFFFF_FFFFL, Long.MIN_VALUE);
        System.out.println(added + " " + exchanged + " " + (long) TOTAL.get(object));

        RATIO.setRelease(object, 2.5);
        System.out.println((double) RATIO.getAndSet(object, -0.0) + " " + (double) RATIO.getAcquire(object));

        SMALL.set(object, (byte) -128);
        FLAG.setOpaque(object, true);
        System.out.println((byte) SMALL.get(object) + " " + (boolean) FLAG.getOpaque(object));

        NAME.set(object, "first");
        String last = (String) NAME.getAndSet(object, "second");
        System.out.println(last + " " + (String) NAME.getVolatile(object));
    }

    private static void statics() {
        SHARED.set(11L);
        System.out.println((long) SHARED.getAndAdd(31L) + " " + shared);
        System.out.println("before the first access");
        System.out.println((int) LAZY.getAndAdd(2) + " " + Lazy.value);
    }

    private static void arrays() {
        long[] longs = new long[3];
        LONGS.setVolatile(longs, 2, 1L << 40);
        System.out.println((long) LONGS.getAndBitwiseOr(longs, 2, 1L) + " " + longs[2]);
        String[] strings = {"a", null};
        boolean set = STRINGS.compareAndSet(strings, 1, (String) null, "b");
        System.out.println(set + " " + (String) STRINGS.getAcquire(strings, 1));
    }

    /** What an access throws gets to the handler of the method that has the access. */
    private static void exceptions(VarHandleOwnTypesExample object) {
        try {
            System.out.println((int) COUNT.get((VarHandleOwnTypesExample) null));
        } catch (NullPointerException e) {
            System.out.println("NullPointerException in " + callerOf(e));
        }
        try {
            LONGS.set(new long[2], 2, 1L);
        } catch (ArrayIndexOutOfBoundsException e) {
            System.out.println(e.getMessage() + " in " + callerOf(e));
        }
        try {
            FIXED.set(object, 8);
        } catch (UnsupportedOperationException e) {
            System.out.println("UnsupportedOperationException in " + callerOf(e));
        }
        System.out.println((int) FIXED.get(object));
    }

    private static String callerOf(Throwable thrown) {
        for (StackTraceElement element : thrown.getStackTrace()) {
            if (element.getClassName().equals(VarHandleOwnTypesExample.class.getName())) {
                return element.getMethodName() + ":" + element.getLineNumber();
            }
        }
        return "nothing";
    }

    private static void inALoop(VarHandleOwnTypesExample object) {
        COUNT.set(object, 0);
        long sum = 0;
        for (int i = 0; i < 20_000; i++) {
            int seen = (int) COUNT.getAcquire(object);
            if (COUNT.weakCompareAndSetPlain(object, seen, seen + 1)) {
                sum += seen;
            }
        }
        System.out.println(sum + " " + object.count);
    }
}
