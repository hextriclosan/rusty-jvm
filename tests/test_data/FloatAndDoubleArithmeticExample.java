package samples.jit;

/**
 * The arithmetic of {@code float} and {@code double}, for the machine code that the
 * just-in-time compiler makes of it. Each result is written as its bits, so that a zero tells
 * its sign and an infinity is told from NaN: sums, differences, products, quotients and
 * remainders with the infinities, NaN and the two zeros, the sign of a number, and a sum in a
 * loop.
 */
public class FloatAndDoubleArithmeticExample {
    public static void main(String[] args) {
        float[] floats = {0.0f, -0.0f, 1.5f, -2.75f, Float.MAX_VALUE, Float.MIN_VALUE, Float.POSITIVE_INFINITY,
            Float.NEGATIVE_INFINITY, Float.NaN};
        double[] doubles = {0.0, -0.0, 1.5, -2.75, Double.MAX_VALUE, Double.MIN_VALUE, Double.POSITIVE_INFINITY,
            Double.NEGATIVE_INFINITY, Double.NaN};
        // every number with the one after it, and with itself
        for (int i = 0; i < floats.length; i++) {
            float a = floats[i];
            float b = floats[(i + 1) % floats.length];
            System.out.println("floats " + a + " and " + b + ": " + ofFloats(a, b) + "; " + ofFloats(a, a));
        }
        for (int i = 0; i < doubles.length; i++) {
            double a = doubles[i];
            double b = doubles[(i + 1) % doubles.length];
            System.out.println("doubles " + a + " and " + b + ": " + ofDoubles(a, b) + "; " + ofDoubles(a, a));
        }
        System.out.println("remainders: " + remainders(7.5f, 2.0f, -7.5, 2.0) + "; " + remainders(-0.0f, 3.0f, 5.0, 0.0)
                + "; " + remainders(Float.POSITIVE_INFINITY, 2.0f, 5.5, Double.NEGATIVE_INFINITY));
        System.out.println("signs: " + signs(0.0f, -0.0) + "; " + signs(Float.NaN, Double.NEGATIVE_INFINITY));
        System.out.println("a sum in a loop: " + sumOfHalves(1000) + " " + sumOfThirds(1000));
    }

    static String bits(float number) {
        return Integer.toHexString(Float.floatToIntBits(number));
    }

    static String bits(double number) {
        return Long.toHexString(Double.doubleToLongBits(number));
    }

    static String ofFloats(float a, float b) {
        float sum = a + b;
        float difference = a - b;
        float product = a * b;
        float quotient = a / b;
        return bits(sum) + " " + bits(difference) + " " + bits(product) + " " + bits(quotient);
    }

    static String ofDoubles(double a, double b) {
        double sum = a + b;
        double difference = a - b;
        double product = a * b;
        double quotient = a / b;
        return bits(sum) + " " + bits(difference) + " " + bits(product) + " " + bits(quotient);
    }

    static String remainders(float a, float b, double c, double d) {
        float remainder = a % b;
        double wideRemainder = c % d;
        return bits(remainder) + " " + bits(wideRemainder);
    }

    static String signs(float a, double b) {
        float turned = -a;
        double wideTurned = -b;
        return bits(turned) + " " + bits(wideTurned);
    }

    static double sumOfHalves(int n) {
        double sum = 0.0;
        double half = 0.5;
        for (int i = 0; i < n; i++) {
            sum = sum + half;
        }
        return sum;
    }

    static float sumOfThirds(int n) {
        float sum = 0.0f;
        float third = 1.0f / 3.0f;
        for (int i = 0; i < n; i++) {
            sum = sum + third * 2.0f - third;
        }
        return sum;
    }
}
