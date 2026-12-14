package samples.concurrency.varhandle.accessmodes;

import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;

/**
 * Access modes of {@code VarHandle}s on a {@code long[]} element, a {@code long} instance field and a
 * {@code long} static field, called directly; a call used as a statement, which drops the result;
 * a static field's handle, whose first access initializes the field's class, and not its creation;
 * and a handle for a {@code final} field, which supports only the modes that read.
 */
public class VarHandleAccessModesExample {
    private static final VarHandle ELEMENT = MethodHandles.arrayElementVarHandle(long[].class);
    private static final VarHandle TOTAL;
    private static final VarHandle COUNTER;
    private static final VarHandle FIXED;

    static {
        try {
            MethodHandles.Lookup lookup = MethodHandles.lookup();
            TOTAL = lookup.findVarHandle(VarHandleAccessModesExample.class, "total", long.class);
            COUNTER = lookup.findStaticVarHandle(VarHandleAccessModesExample.class, "counter", long.class);
            FIXED = lookup.findVarHandle(VarHandleAccessModesExample.class, "fixed", long.class);
        } catch (ReflectiveOperationException e) {
            throw new ExceptionInInitializerError(e);
        }
    }

    private static long counter;
    private long total;
    private final long fixed = 42;

    public static void main(String[] args) {
        element();
        instanceField();
        staticField();
        lazyInitialization();
        readOnly();
    }

    private static void element() {
        long[] array = new long[2];
        ELEMENT.setVolatile(array, 1, 1L << 40);
        System.out.println("element getVolatile: " + (long) ELEMENT.getVolatile(array, 1));
        System.out.println("element compareAndSet: " + ELEMENT.compareAndSet(array, 1, 1L << 40, -1L));
        System.out.println("element getAndBitwiseAnd: " + (long) ELEMENT.getAndBitwiseAnd(array, 1, 0xFFFF_0000_0000L));
        System.out.println("element getAndBitwiseOr: " + (long) ELEMENT.getAndBitwiseOr(array, 1, 0xFL));
        System.out.println("element getAndBitwiseXor: " + (long) ELEMENT.getAndBitwiseXor(array, 1, 0x3L));
        // Statements: compiled with a void call site, so the result is dropped.
        ELEMENT.getAndAdd(array, 0, 5L);
        ELEMENT.getAndSet(array, 1, 9L);
        ELEMENT.compareAndExchange(array, 0, 5L, 6L);
        System.out.println("element after statements: " + array[0] + " " + array[1]);
    }

    private static void instanceField() {
        VarHandleAccessModesExample holder = new VarHandleAccessModesExample();
        TOTAL.set(holder, 1L << 35);
        System.out.println("field get: " + (long) TOTAL.get(holder));
        System.out.println("field compareAndSet: " + TOTAL.compareAndSet(holder, 1L << 35, 3L << 35));
        System.out.println("field getAndAdd: " + (long) TOTAL.getAndAdd(holder, -1L));
        System.out.println("field getAcquire: " + (long) TOTAL.getAcquire(holder));
    }

    private static void staticField() {
        COUNTER.set(-7L);
        System.out.println("static get: " + (long) COUNTER.get());
        System.out.println("static getAndAdd: " + (long) COUNTER.getAndAdd(10L));
        System.out.println("static compareAndExchange: " + (long) COUNTER.compareAndExchange(3L, 4L));
        System.out.println("static field now: " + counter);
    }

    static class Lazy {
        static long value = 11;

        static {
            System.out.println("Lazy initialized");
        }
    }

    private static void lazyInitialization() {
        VarHandle value;
        try {
            value = MethodHandles.lookup().findStaticVarHandle(Lazy.class, "value", long.class);
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
        System.out.println("lazy handle created");
        System.out.println("lazy getAndAdd: " + (long) value.getAndAdd(1L));
        System.out.println("lazy get: " + (long) value.get());
    }

    private static void readOnly() {
        VarHandleAccessModesExample holder = new VarHandleAccessModesExample();
        System.out.println("final get: " + (long) FIXED.get(holder));
        System.out.println("final getVolatile: " + (long) FIXED.getVolatile(holder));
        System.out.println("final supports set: " + FIXED.isAccessModeSupported(VarHandle.AccessMode.SET));
        try {
            FIXED.set(holder, 1L);
            System.out.println("final set: no exception");
        } catch (UnsupportedOperationException e) {
            System.out.println("final set: " + e);
        }
        try {
            boolean swapped = FIXED.compareAndSet(holder, 42L, 1L);
            System.out.println("final compareAndSet: " + swapped);
        } catch (UnsupportedOperationException e) {
            System.out.println("final compareAndSet: " + e);
        }
        System.out.println("final field now: " + holder.fixed);
    }
}
