package samples.jni.variadic;

// Every method takes one argument of each type, and then more ints and doubles than a calling
// convention has registers for, so that a native caller passes some of them on the stack.
class Base {
    static int voidCalls;
    int marker;

    Base() {
    }

    Base(int value) {
        if (value < 0) {
            throw new IllegalArgumentException("constructor");
        }
        marker = value;
    }

    Base(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        marker = 42;
    }

    static void validate(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        if (!z || b != -101 || c != 0xabcd || s != -23456 || i != 123456
                || j != 0x1122334455667788L || f != 1.25f || d != -2.5 || object == null
                || i1 != 1 || i2 != 2 || i3 != 3 || i4 != 4 || i5 != 5
                || d1 != 1.0 || d2 != 2.0 || d3 != 3.0 || d4 != 4.0
                || d5 != 5.0 || d6 != 6.0 || d7 != 7.0 || d8 != 8.0) {
            throw new AssertionError("unexpected arguments: " + z + " " + b + " " + (int) c + " " + s
                    + " " + i + " " + j + " " + f + " " + d + " " + object
                    + " " + i1 + " " + i2 + " " + i3 + " " + i4 + " " + i5
                    + " " + d1 + " " + d2 + " " + d3 + " " + d4 + " " + d5 + " " + d6 + " " + d7 + " " + d8);
        }
    }

    Object valueObject(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return object;
    }

    static Object staticObject(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return object;
    }

    boolean valueBoolean(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return true;
    }

    static boolean staticBoolean(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return true;
    }

    byte valueByte(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return -101;
    }

    static byte staticByte(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return -101;
    }

    char valueChar(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 0xabcd;
    }

    static char staticChar(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 0xabcd;
    }

    short valueShort(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return -23456;
    }

    static short staticShort(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return -23456;
    }

    int valueInt(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 123456;
    }

    static int staticInt(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 123456;
    }

    long valueLong(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 0x1122334455667788L;
    }

    static long staticLong(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 0x1122334455667788L;
    }

    float valueFloat(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 1.25f;
    }

    static float staticFloat(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 1.25f;
    }

    double valueDouble(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return -2.5;
    }

    static double staticDouble(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return -2.5;
    }

    void valueVoid(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        voidCalls++;
    }

    static void staticVoid(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        voidCalls++;
    }

    int zero() {
        return 9;
    }

    static int staticZero() {
        return 10;
    }

    int throwing() {
        throw new IllegalArgumentException("method");
    }

    static int staticThrowing() {
        throw new IllegalArgumentException("static");
    }

    static boolean isTrue(boolean value) {
        return value;
    }

    // nothing overrides it, so a virtual call of it runs it, whatever the receiver
    private int secret() {
        return 1;
    }
}

class Child extends Base {
    // not an override of the private Base.secret
    int secret() {
        return 2;
    }

    @Override
    int valueInt(
            boolean z, byte b, char c, short s, int i, long j, float f, double d, Object object,
            int i1, int i2, int i3, int i4, int i5,
            double d1, double d2, double d3, double d4, double d5, double d6, double d7, double d8) {
        validate(z, b, c, s, i, j, f, d, object, i1, i2, i3, i4, i5, d1, d2, d3, d4, d5, d6, d7, d8);
        return 654321;
    }

    @Override
    int zero() {
        return 11;
    }
}

public class JniVariadicDemo {
    static {
        System.loadLibrary("jni_test_lib");
    }

    // Calls the methods and constructors of `base` with every variadic JNI function, the ones
    // taking `...` and the ones taking a `va_list`, and names a failed check on stderr.
    private static native boolean verify(Object receiver, Class<?> base);

    // Passes the int where Base.isTrue takes a boolean, through `...` or a `va_list`.
    private static native boolean asBoolean(Class<?> base, int value, boolean asList);

    public static void main(String[] args) {
        System.out.println("variadic calls: " + (verify(new Child(), Base.class) ? "passed" : "failed"));
        // a boolean argument is an int by the time it is passed, and its low byte is the boolean
        for (int value : new int[] {0, 1, 2, 255, 256, 257, -256}) {
            System.out.println("boolean argument " + value + ": "
                    + asBoolean(Base.class, value, false) + " " + asBoolean(Base.class, value, true));
        }
    }
}
