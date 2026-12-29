package samples.jit;

/**
 * The arithmetic of {@code int} and {@code long}, for the machine code that the just-in-time
 * compiler makes of it: sums, differences and products that wrap, quotients and remainders
 * with the least number and -1, shifts by more than the bits of the number, and a division
 * by zero, which compiled code leaves to the interpreter to throw.
 */
public class IntAndLongArithmeticExample {
    public static void main(String[] args) {
        System.out.println("sums: " + sums(Integer.MAX_VALUE, 1, Long.MIN_VALUE, -1L));
        System.out.println("products: " + products(46341, 3037000500L));
        System.out.println("quotients: " + quotients(Integer.MIN_VALUE, -1, Long.MIN_VALUE, -1L) + "; "
                + quotients(-7, 2, 7L, -2L));
        System.out.println("shifts: " + shifts(1, 33, 1L, 65) + "; " + shifts(-16, 2, -16L, 2));
        System.out.println("bits: " + bits(0x0ff0, 0x3c3c, 0xff00ff00ff00ff00L, 0x0f0f0f0f0f0f0f0fL));
        System.out.println("signs: " + signs(Integer.MIN_VALUE, Long.MIN_VALUE) + "; " + signs(5, -6L));
        System.out.println("a sum of squares in a loop: " + sumOfSquares(1000));
        System.out.println("a division by zero: " + byZero(10, 0) + ", and by five: " + byZero(10, 5));
        System.out.println("a remainder of a long by zero: " + longRemainderByZero(10L, 0L) + ", and by three: "
                + longRemainderByZero(10L, 3L));
        System.out.println("where a division by zero is thrown: " + whereItIsThrown());
    }

    static String sums(int a, int b, long c, long d) {
        int sum = a + b;
        int difference = b - a;
        long wideSum = c + d;
        long wideDifference = d - c;
        return sum + " " + difference + " " + wideSum + " " + wideDifference;
    }

    static String products(int a, long b) {
        int product = a * a;
        long wideProduct = b * b;
        return product + " " + wideProduct;
    }

    static String quotients(int a, int b, long c, long d) {
        int quotient = a / b;
        int remainder = a % b;
        long wideQuotient = c / d;
        long wideRemainder = c % d;
        return quotient + " " + remainder + " " + wideQuotient + " " + wideRemainder;
    }

    static String shifts(int a, int count, long b, int wideCount) {
        int left = a << count;
        int right = a >> count;
        int rightWithZeros = a >>> count;
        long wideLeft = b << wideCount;
        long wideRight = b >> wideCount;
        long wideRightWithZeros = b >>> wideCount;
        return left + " " + right + " " + rightWithZeros + " " + wideLeft + " " + wideRight + " " + wideRightWithZeros;
    }

    static String bits(int a, int b, long c, long d) {
        int and = a & b;
        int or = a | b;
        int xor = a ^ b;
        long wideAnd = c & d;
        long wideOr = c | d;
        long wideXor = c ^ d;
        return and + " " + or + " " + xor + " " + wideAnd + " " + wideOr + " " + wideXor;
    }

    static String signs(int a, long b) {
        int turned = -a;
        long wideTurned = -b;
        return turned + " " + wideTurned;
    }

    static long sumOfSquares(int n) {
        long sum = 0;
        for (int i = 1; i <= n; i++) {
            sum = sum + (long) i * i;
        }
        return sum;
    }

    static int divide(int a, int b) {
        int quotient = a / b;
        return quotient;
    }

    static String byZero(int a, int b) {
        try {
            return "quotient " + divide(a, b);
        } catch (ArithmeticException e) {
            return e.getMessage();
        }
    }

    static String longRemainderByZero(long a, long b) {
        long kept = a;
        try {
            long remainder = a % b;
            return "remainder " + remainder;
        } catch (ArithmeticException e) {
            // the frame is as it was before the instruction: its locals are what they were
            return e.getMessage() + " with " + kept + " and " + b;
        }
    }

    static String whereItIsThrown() {
        try {
            return "quotient " + divide(1, 0);
        } catch (ArithmeticException e) {
            StackTraceElement top = e.getStackTrace()[0];
            StackTraceElement below = e.getStackTrace()[1];
            return top.getMethodName() + " at line " + top.getLineNumber() + ", called by " + below.getMethodName()
                    + " at line " + below.getLineNumber();
        }
    }
}
