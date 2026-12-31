package samples.jit;

/** Static methods of the JDK that the compiler has machine code for, in place of a call. */
public class KnownMethodsExample {
    private static final long[] DOUBLES = {
        0L, Long.MIN_VALUE, 1L, 0x8000000000000001L,
        0x3FE0000000000000L, 0xBFE0000000000000L, 0x3FF8000000000000L, 0xBFF8000000000000L,
        0x4004000000000000L, 0xC004000000000000L, 0x400C000000000000L, 0x3FDFFFFFFFFFFFFFL,
        0x4330000000000000L, 0x432FFFFFFFFFFFFFL, 0xC32FFFFFFFFFFFFFL, 0x4000000000000000L,
        0x0010000000000000L, 0x000FFFFFFFFFFFFFL, 0x7FEFFFFFFFFFFFFFL, 0xFFEFFFFFFFFFFFFFL,
        0x7FF0000000000000L, 0xFFF0000000000000L, 0x7FF8000000000000L, 0x7FF8000000ABCDEFL,
        0xFFF8000000000123L, 0x41DFFFFFFFC00000L, 0x3FB999999999999AL, 0x40C81C8000000000L,
    };
    private static final int[] FLOATS = {
        0, Integer.MIN_VALUE, 1, 0x3F800000, 0xBFC00000, 0x7F7FFFFF, 0x7F800000, 0xFF800000,
        0x7FC00000, 0x7FC12345, 0xFFC00001, 0x00800000,
    };

    public static void main(String[] args) {
        for (int round = 0; round < 30; round++) {
            bits(round);
            roots(round);
            integers(round);
            inside(round);
            nothingElse(round, 0.75);
        }
        for (long bits : DOUBLES) {
            double number = Double.longBitsToDouble(bits);
            System.out.println(number + ": " + Math.sqrt(number) + " " + Math.floor(number) + " "
                    + Math.ceil(number) + " " + Math.rint(number) + " " + Math.abs(number));
        }
        System.out.println("bits: " + Long.toHexString(bits(1)));
        System.out.println("roots: " + Long.toHexString(roots(1)));
        System.out.println("integers: " + Long.toHexString(integers(1)));
        System.out.println("inside: " + Long.toHexString(inside(1)));
        System.out.println("nothing else: " + nothingElse(2.25, -1.5));
        System.out.println("on the stack: " + onTheStack(2.25, 7, 6.25f));
    }

    /** The bits of a number go there and back, those of every NaN as well. */
    private static long bits(int round) {
        long hash = round;
        for (long bits : DOUBLES) {
            hash = hash * 31 + Double.doubleToRawLongBits(Double.longBitsToDouble(bits));
            hash = hash * 31 + Double.doubleToLongBits(Double.longBitsToDouble(bits));
        }
        for (int bits : FLOATS) {
            hash = hash * 31 + Float.floatToRawIntBits(Float.intBitsToFloat(bits));
            hash = hash * 31 + Float.floatToIntBits(Float.intBitsToFloat(bits));
        }
        return hash;
    }

    private static long roots(int round) {
        long hash = round;
        for (long bits : DOUBLES) {
            double number = Double.longBitsToDouble(bits);
            hash = hash * 31 + Double.doubleToLongBits(Math.sqrt(number));
            hash = hash * 31 + Double.doubleToLongBits(StrictMath.sqrt(number + round));
        }
        return hash;
    }

    private static long integers(int round) {
        long hash = round;
        for (long bits : DOUBLES) {
            double number = Double.longBitsToDouble(bits);
            hash = hash * 31 + Double.doubleToLongBits(Math.floor(number));
            hash = hash * 31 + Double.doubleToLongBits(Math.ceil(number));
            hash = hash * 31 + Double.doubleToLongBits(Math.rint(number));
            hash = hash * 31 + Double.doubleToLongBits(StrictMath.floor(-number));
            hash = hash * 31 + Double.doubleToLongBits(StrictMath.ceil(-number));
            hash = hash * 31 + Double.doubleToLongBits(StrictMath.rint(-number));
        }
        return hash;
    }

    /** Small methods that call such a method, which are no calls either. */
    private static long inside(int round) {
        long hash = round;
        for (long bits : DOUBLES) {
            hash = hash * 31 + rawBitsOfTheSum(Double.longBitsToDouble(bits), round);
            hash = hash * 31 + (long) length(round, bits & 0xFFFF);
        }
        return hash;
    }

    private static long rawBitsOfTheSum(double number, int other) {
        return Double.doubleToRawLongBits(Math.floor(other) + Double.longBitsToDouble(16L)) ^ (long) number;
    }

    private static double length(double x, double y) {
        return Math.sqrt(x * x + y * y);
    }

    /** Too long to be inside its caller, with no call but of such methods. */
    private static double nothingElse(double x, double y) {
        double sum = Math.sqrt(x) + Math.floor(y) + Math.ceil(y) + Math.rint(y);
        sum += StrictMath.sqrt(x) + StrictMath.floor(x) + StrictMath.ceil(x) + StrictMath.rint(x);
        return sum + Double.longBitsToDouble(Double.doubleToRawLongBits(x));
    }

    /** What is below the argument on the operand stack stays there. */
    private static String onTheStack(double number, long below, float narrow) {
        double sum = below + Math.sqrt(number) * (below - Math.floor(number) - Math.ceil(number));
        int bits = 3 + Float.floatToRawIntBits(narrow);
        return sum + " " + bits + " " + Float.intBitsToFloat(bits - 3);
    }
}
