import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.invoke.VarHandle;
import java.lang.reflect.Array;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.List;
import java.util.function.Function;
import java.util.function.IntFunction;

/** Classes with the names that descriptors have for the primitive types, as obfuscators make. */
public class OneLetterNamesExample {
    public static void main(String[] args) throws Throwable {
        classes();
        arrays();
        reflection();
        handles();
        failures();
    }

    private static void classes() throws Exception {
        System.out.println("-- classes");
        B b = new I(7);
        System.out.println(b.get(1) + ", " + b + ", " + (b instanceof I) + ", " + (b instanceof J));
        System.out.println(C.count + ", " + C.next() + ", " + J.LENGTH + ", " + new S(1, 2L, b) + ", " + F.Z);
        for (Class<?> type : List.of(B.class, C.class, D.class, F.class, I.class, J.class, S.class, V.class, Z.class)) {
            System.out.println(type + ", " + type.getName() + ", " + type.isPrimitive() + ", "
                    + type.descriptorString() + ", " + (Class.forName(type.getName()) == type) + ", "
                    + type.getSuperclass() + ", " + type.getModule().isNamed());
        }
        for (Class<?> type : List.of(byte.class, int.class, void.class, boolean.class)) {
            System.out.println(type + ", " + type.isPrimitive() + ", " + type.descriptorString() + ", "
                    + type.getSuperclass() + ", " + type.getModule().isNamed());
        }
        for (String name : List.of("int", "byte", "void", "LI;", "[int", "[V")) {
            try {
                System.out.println(Class.forName(name));
            } catch (ClassNotFoundException | NoClassDefFoundError e) {
                System.out.println("not found: " + name);
            }
        }
    }

    private static void arrays() throws Exception {
        System.out.println("-- arrays");
        Object[] arrays = {new B[2], new byte[2], new I[2][3], new int[2][3], new Z[0], new boolean[0], new J[1], new long[1]};
        for (Object array : arrays) {
            Class<?> type = array.getClass();
            System.out.println(type + ", " + type.getComponentType() + ", " + type.getSimpleName() + ", "
                    + (Class.forName(type.getName()) == type) + ", " + (array instanceof Object[]) + ", "
                    + (array instanceof B[]) + ", " + (array instanceof B[][]) + ", " + (array instanceof byte[]));
        }
        System.out.println(Array.newInstance(I.class, 2).getClass() + ", " + Array.newInstance(int.class, 2).getClass()
                + ", " + Array.newInstance(I.class, 2, 2).getClass() + ", " + I.class.arrayType());
        B[] bs = new I[] {new I(1), null};
        try {
            bs[1] = new B();
        } catch (ArrayStoreException e) {
            System.out.println(e);
        }
        System.arraycopy(new I[] {new I(3)}, 0, bs, 1, 1);
        System.out.println(Arrays.toString(bs));
        try {
            System.arraycopy(new int[1], 0, bs, 0, 1);
        } catch (ArrayStoreException e) {
            System.out.println(e.getMessage());
        }
    }

    private static void reflection() throws Exception {
        System.out.println("-- reflection");
        for (Method method : List.of(B.class.getDeclaredMethod("get", int.class), B.class.getDeclaredMethod("get", I.class))) {
            System.out.println(method + ", " + method.invoke(new B(), method.getParameterTypes()[0] == int.class ? 5 : new I(6)));
        }
        for (String name : List.of("number", "letter")) {
            Field field = D.class.getDeclaredField(name);
            System.out.println(field + ", " + field.getType().isPrimitive() + ", " + field.get(new D()));
        }
        System.out.println(Arrays.toString(S.class.getRecordComponents()));
        System.out.println(S.class.getDeclaredConstructors()[0]);
        System.out.println(I.class.getConstructor(int.class).newInstance(4));
    }

    private static void handles() throws Throwable {
        System.out.println("-- handles");
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle ofInt = lookup.findVirtual(B.class, "get", MethodType.methodType(int.class, int.class));
        MethodHandle ofI = lookup.findVirtual(B.class, "get", MethodType.methodType(I.class, I.class));
        System.out.println(ofInt + ", " + (int) ofInt.invokeExact(new B(), 8) + ", " + ofI + ", "
                + (I) ofI.invokeExact(new B(), new I(9)));
        VarHandle number = lookup.findVarHandle(D.class, "number", double.class);
        VarHandle letter = lookup.findVarHandle(D.class, "letter", D.class);
        D d = new D();
        letter.set(d, d);
        number.set(d, 2.5);
        System.out.println(number.varType() + ", " + letter.varType() + ", " + (d.letter == d) + ", " + d.number);
        IntFunction<I> make = I::new;
        Function<I, B> same = i -> i;
        System.out.println(make.apply(11) + ", " + same.apply(new I(12)));
        System.out.println(MethodType.fromMethodDescriptorString("(ILI;[B[LB;)V", B.class.getClassLoader()));
        Object shape = new S(3, 4L, null);
        System.out.println(switch (shape) {
            case S(int i, long j, B b) when b == null -> "S of " + i + " and " + j;
            default -> "another";
        });
    }

    private static void failures() {
        System.out.println("-- failures");
        Object b = new B();
        try {
            System.out.println((I) b);
        } catch (ClassCastException e) {
            System.out.println(e.getMessage());
        }
        try {
            System.out.println((B[]) (Object) new byte[1]);
        } catch (ClassCastException e) {
            System.out.println(e.getMessage());
        }
        try {
            Z.fail();
        } catch (V e) {
            System.out.println(e + ", " + e.getStackTrace()[0]);
        }
    }
}

class B {
    int get(int i) {
        return i + 1;
    }

    I get(I i) {
        return i;
    }
}

class C {
    static int count = 3;

    static int next() {
        return ++count;
    }
}

class D {
    double number = 1.5;
    D letter;
}

enum F {
    Z, B
}

class I extends B implements J {
    private final int value;

    public I(int value) {
        this.value = value;
    }

    @Override
    public String toString() {
        return "I of " + value;
    }
}

interface J {
    int LENGTH = "length".length();
}

record S(int i, long j, B b) {
    @Override
    public String toString() {
        return "S[" + i + ", " + j + ", " + (b == null ? "none" : b.getClass().getName()) + "]";
    }
}

class V extends RuntimeException {
    V(String message) {
        super(message);
    }
}

class Z {
    static void fail() {
        throw new V("no");
    }
}
