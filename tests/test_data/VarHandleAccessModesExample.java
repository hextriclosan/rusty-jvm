package samples.concurrency.varhandle.accessmodes;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.VarHandle;

/**
 * Access modes of {@code VarHandle}s on a {@code long[]} element, a {@code long} instance field and a
 * {@code long} static field, called directly; a call used as a statement, which drops the result;
 * a static field's handle, whose first access initializes the field's class, and not its creation;
 * a handle for a {@code final} field, which supports only the modes that read; call sites of other
 * types than the handle's, which are adapted as {@code asType} adapts them or rejected; fields and
 * array elements narrower than an {@code int}, and of floating-point types; and members found in a
 * superclass or a superinterface, and a field looked up by the wrong type.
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
        conversions();
        exactBehavior();
        narrowAndFloating();
        inherited();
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

    private static byte smallCounter = 100;
    private int small = 3;
    private byte tiny = -1;
    private short half = -2;
    private char letter = 'a';
    private boolean flag;
    private double ratio = 0.5;
    private float scale = 1.5f;

    private static void conversions() {
        VarHandleAccessModesExample holder = new VarHandleAccessModesExample();
        // An int widened to the long the handle takes, and a long boxed for a call site of Object.
        System.out.println("widened argument: " + (long) TOTAL.getAndAdd(holder, 1));
        Object boxed = TOTAL.get(holder);
        System.out.println("boxed result: " + boxed + " " + boxed.getClass().getSimpleName());
        VarHandle small = handle("small", int.class);
        System.out.println("widened result: " + (long) small.get(holder));
        small.set(holder, Integer.valueOf(9));
        System.out.println("unboxed argument: " + holder.small);
        // A box passed as a reference type that is not its wrapper is unboxed and widened.
        TOTAL.set(holder, (Object) Integer.valueOf(5));
        System.out.println("unboxed and widened: " + holder.total);
        small.set(holder, (Number) Short.valueOf((short) 7));
        System.out.println("number unboxed: " + holder.small);
        small.set(holder, (Object) Character.valueOf('c'));
        System.out.println("char unboxed as int: " + holder.small);
        attempt("narrowed argument", () -> handle("tiny", byte.class).set(holder, 300));
        attempt("boolean as int", () -> small.set(holder, true));
        attempt("unboxed null", () -> small.set(holder, (Integer) null));
        attempt("unboxed other wrapper", () -> small.set(holder, (Object) Long.valueOf(1)));
        attempt("result cast", () -> {
            String text = (String) ELEMENT_OF_OBJECTS.get(new Object[] {Integer.valueOf(1)}, 0);
            System.out.println(text);
        });
    }

    private static final VarHandle ELEMENT_OF_OBJECTS = MethodHandles.arrayElementVarHandle(Object[].class);

    private static void exactBehavior() {
        VarHandleAccessModesExample holder = new VarHandleAccessModesExample();
        VarHandle exact = TOTAL.withInvokeExactBehavior();
        exact.set(holder, 5L);
        System.out.println("exact get: " + (long) exact.get(holder));
        attempt("exact widened", () -> exact.set(holder, 5));
        attempt("exact boxed", () -> {
            Object value = exact.get(holder);
            System.out.println(value);
        });
        // The type is checked before the mode is found unsupported, and before a class is initialized.
        VarHandle exactFixed = FIXED.withInvokeExactBehavior();
        attempt("exact final set", () -> exactFixed.set(holder, 1));
        VarHandle exactLazy = staticHandle(LazyExact.class, "value", long.class).withInvokeExactBehavior();
        attempt("exact lazy widened", () -> exactLazy.set(1));
        System.out.println("exact lazy get: " + (long) exactLazy.get());
    }

    static class LazyExact {
        static long value = 3;

        static {
            System.out.println("LazyExact initialized");
        }
    }

    private static void narrowAndFloating() {
        VarHandleAccessModesExample holder = new VarHandleAccessModesExample();
        VarHandle tiny = handle("tiny", byte.class);
        System.out.println("byte compareAndSet: " + tiny.compareAndSet(holder, (byte) -1, (byte) 5) + " " + holder.tiny);
        System.out.println("byte getAndAdd: " + (byte) tiny.getAndAdd(holder, (byte) -9) + " " + holder.tiny);
        tiny.setVolatile(holder, (byte) -128);
        System.out.println("byte volatile: " + (byte) tiny.getVolatile(holder));
        VarHandle half = handle("half", short.class);
        System.out.println("short compareAndExchange: " + (short) half.compareAndExchange(holder, (short) -2, (short) 300) + " " + holder.half);
        VarHandle letter = handle("letter", char.class);
        System.out.println("char getAndSet: " + (char) letter.getAndSet(holder, 'z') + " " + holder.letter);
        letter.set(holder, '￿');
        System.out.println("high char compareAndExchange: " + (int) (char) letter.compareAndExchange(holder, '￿', 'b') + " " + holder.letter);
        VarHandle smallStatic = staticHandle(VarHandleAccessModesExample.class, "smallCounter", byte.class);
        System.out.println("static byte getAndAdd: " + (byte) smallStatic.getAndAdd((byte) 100) + " " + smallCounter);
        VarHandle flag = handle("flag", boolean.class);
        System.out.println("boolean compareAndSet: " + flag.compareAndSet(holder, false, true) + " " + (boolean) flag.get(holder));
        VarHandle ratio = handle("ratio", double.class);
        ratio.set(holder, 2.25);
        System.out.println("double getAndAdd: " + (double) ratio.getAndAdd(holder, 1.0) + " " + holder.ratio);
        VarHandle scale = handle("scale", float.class);
        System.out.println("float compareAndSet: " + scale.compareAndSet(holder, 1.5f, -0.25f) + " " + (float) scale.getVolatile(holder));

        byte[] bytes = new byte[5];
        VarHandle byteElement = MethodHandles.arrayElementVarHandle(byte[].class);
        System.out.println("last byte compareAndSet: " + byteElement.compareAndSet(bytes, 4, (byte) 0, (byte) -3) + " " + bytes[4] + " " + bytes[3]);
        System.out.println("byte element getAndAdd: " + (byte) byteElement.getAndAdd(bytes, 4, (byte) 1) + " " + bytes[4]);
        boolean[] flags = new boolean[1];
        System.out.println("boolean element compareAndSet: " + MethodHandles.arrayElementVarHandle(boolean[].class).compareAndSet(flags, 0, false, true) + " " + flags[0]);
        short[] shorts = new short[3];
        System.out.println("last short getAndSet: " + (short) MethodHandles.arrayElementVarHandle(short[].class).getAndSet(shorts, 2, (short) -7) + " " + shorts[2]);
        char[] chars = new char[2];
        VarHandle charElement = MethodHandles.arrayElementVarHandle(char[].class);
        charElement.setVolatile(chars, 1, 'q');
        System.out.println("char element: " + chars[1]);
        charElement.set(chars, 0, '￾');
        System.out.println("high char element compareAndSet: " + charElement.compareAndSet(chars, 0, '￾', 'r') + " " + chars[0]);
        double[] doubles = new double[2];
        VarHandle doubleElement = MethodHandles.arrayElementVarHandle(double[].class);
        doubleElement.setVolatile(doubles, 1, -1.5);
        System.out.println("double element: " + (double) doubleElement.getVolatile(doubles, 1));
    }

    static class Base {
        long inheritedValue = 21;

        String describe() {
            return "base " + inheritedValue;
        }
    }

    static class Derived extends Base {
    }

    interface Limits {
        long LIMIT = 77;
    }

    static class Bounded implements Limits {
    }

    private static void inherited() {
        Derived derived = new Derived();
        VarHandle inherited;
        MethodHandle describe;
        try {
            inherited = MethodHandles.lookup().findVarHandle(Derived.class, "inheritedValue", long.class);
            describe = MethodHandles.lookup().findVirtual(Derived.class, "describe", MethodType.methodType(String.class));
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
        System.out.println("inherited getAndAdd: " + (long) inherited.getAndAdd(derived, 1L) + " " + derived.inheritedValue);
        try {
            System.out.println("inherited method: " + (String) describe.invokeExact(derived));
        } catch (Throwable e) {
            throw new AssertionError(e);
        }
        System.out.println("inherited method declared by: "
                + MethodHandles.lookup().revealDirect(describe).getDeclaringClass().getSimpleName());
        System.out.println("interface field: " + (long) staticHandle(Bounded.class, "LIMIT", long.class).get());
        try {
            MethodHandles.lookup().findVarHandle(Derived.class, "inheritedValue", int.class);
            System.out.println("wrong type lookup: no exception");
        } catch (ReflectiveOperationException e) {
            System.out.println("wrong type lookup: " + e.getClass().getName());
        }
    }

    private static VarHandle staticHandle(Class<?> owner, String name, Class<?> type) {
        try {
            return MethodHandles.lookup().findStaticVarHandle(owner, name, type);
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
    }

    private static VarHandle handle(String name, Class<?> type) {
        try {
            return MethodHandles.lookup().findVarHandle(VarHandleAccessModesExample.class, name, type);
        } catch (ReflectiveOperationException e) {
            throw new AssertionError(e);
        }
    }

    private static void attempt(String label, Runnable action) {
        try {
            action.run();
            System.out.println(label + ": no exception");
        } catch (RuntimeException e) {
            System.out.println(label + ": " + e.getClass().getName());
        }
    }
}
