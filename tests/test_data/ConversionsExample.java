package samples.jit;

/**
 * The conversions of one type of number to another, for the machine code that the just-in-time
 * compiler makes of them: each of the fifteen, with numbers that the type they go to has no
 * room for, with NaN and with the infinities.
 */
public class ConversionsExample {
    public static void main(String[] args) {
        int[] ints = {0, -1, 127, 128, -129, 65535, 65536, 16777217, Integer.MAX_VALUE, Integer.MIN_VALUE};
        for (int number : ints) {
            System.out.println("int " + number + ": " + ofAnInt(number));
        }
        long[] longs = {-1L, 2147483648L, -2147483649L, 9007199254740993L, Long.MAX_VALUE, Long.MIN_VALUE};
        for (long number : longs) {
            System.out.println("long " + number + ": " + ofALong(number));
        }
        float[] floats = {-0.0f, 1.9f, -1.9f, 2147483648.0f, -1.0e19f, Float.MAX_VALUE, Float.POSITIVE_INFINITY,
            Float.NEGATIVE_INFINITY, Float.NaN};
        for (float number : floats) {
            System.out.println("float " + number + ": " + ofAFloat(number));
        }
        double[] doubles = {-0.0, 1.9, -1.9, 2147483647.5, -9.3e18, 1.0e300, 1.0e-300, Double.POSITIVE_INFINITY,
            Double.NEGATIVE_INFINITY, Double.NaN};
        for (double number : doubles) {
            System.out.println("double " + number + ": " + ofADouble(number));
        }
        System.out.println("a sum of halves in a loop: " + halves(1000));
    }

    static String ofAnInt(int number) {
        long wide = number;
        float single = number;
        double twice = number;
        byte low = (byte) number;
        char unsigned = (char) number;
        short lower = (short) number;
        return wide + " " + single + " " + twice + " " + low + " " + (int) unsigned + " " + lower;
    }

    static String ofALong(long number) {
        int narrow = (int) number;
        float single = number;
        double twice = number;
        return narrow + " " + single + " " + twice;
    }

    static String ofAFloat(float number) {
        int whole = (int) number;
        long wide = (long) number;
        double twice = number;
        return whole + " " + wide + " " + twice;
    }

    static String ofADouble(double number) {
        int whole = (int) number;
        long wide = (long) number;
        float single = (float) number;
        return whole + " " + wide + " " + single;
    }

    static long halves(int n) {
        double sum = 0;
        for (int i = 0; i < n; i++) {
            sum = sum + (double) i / 2;
        }
        return (long) sum + (int) (float) sum;
    }
}
