package samples.jit;

/**
 * Loops, calls and recursion, for the code that the just-in-time compiler makes of a method.
 * The interpreter loop enters that code at the start of a method, at the head of a loop and
 * after a call, and the code leaves at each call and at each return. The results are those of
 * the interpreter whichever way a method runs, and whenever it gets its code: before its first
 * call, or in the middle of a loop.
 */
public class CompiledCallsExample {
    public static void main(String[] args) {
        System.out.println("a loop: " + sumTo(1_000));
        System.out.println("a loop in a loop: " + triangle(40));
        System.out.println("a call in a loop: " + sumOfSquares(100));
        System.out.println("arguments of each kind: "
                + mix(7, 1L << 40, 2.5f, 1.25, "seven", new int[]{1, 2, 3}));
        System.out.println("a call on an object: " + new Counter(5).add(3).add(4).value());
        System.out.println("a call by an interface: " + apply(new Twice(), 21) + " " + apply(new Negated(), 21));
        System.out.println("a method that overrides: " + describe(new Counter(1)) + " " + describe(new Loud(2)));
        System.out.println("recursion: " + factorial(15) + " " + fibonacci(20));
        System.out.println("recursion of two methods: " + isEven(1_000) + " " + isEven(777));
        System.out.println("deep recursion: " + depth(3_000));
        System.out.println("a loop that is left from its middle: " + firstMultiple(7, 100));
    }

    static long sumTo(int n) {
        long sum = 0;
        for (int i = 1; i <= n; i++) {
            sum += i;
        }
        return sum;
    }

    static int triangle(int n) {
        int count = 0;
        for (int i = 0; i < n; i++) {
            for (int j = 0; j <= i; j++) {
                count++;
            }
        }
        return count;
    }

    static int square(int x) {
        return x * x;
    }

    static long sumOfSquares(int n) {
        long sum = 0;
        for (int i = 1; i <= n; i++) {
            sum += square(i);
        }
        return sum;
    }

    static String mix(int i, long l, float f, double d, String s, int[] array) {
        long whole = i + l + array.length;
        double broken = f + d;
        return whole + " " + broken + " " + s + array[2];
    }

    static class Counter {
        int value;

        Counter(int value) {
            this.value = value;
        }

        Counter add(int n) {
            value += n;
            return this;
        }

        int value() {
            return value;
        }

        String name() {
            return "a counter at " + value;
        }
    }

    static class Loud extends Counter {
        Loud(int value) {
            super(value);
        }

        @Override
        String name() {
            return "A COUNTER AT " + value;
        }
    }

    static String describe(Counter counter) {
        return counter.name();
    }

    interface Change {
        int of(int x);
    }

    static class Twice implements Change {
        @Override
        public int of(int x) {
            return 2 * x;
        }
    }

    static class Negated implements Change {
        @Override
        public int of(int x) {
            return -x;
        }
    }

    static int apply(Change change, int x) {
        return change.of(x);
    }

    static long factorial(int n) {
        return n <= 1 ? 1 : n * factorial(n - 1);
    }

    static int fibonacci(int n) {
        return n < 2 ? n : fibonacci(n - 1) + fibonacci(n - 2);
    }

    static boolean isEven(int n) {
        return n == 0 || isOdd(n - 1);
    }

    static boolean isOdd(int n) {
        return n != 0 && isEven(n - 1);
    }

    static int depth(int n) {
        return n == 0 ? 0 : 1 + depth(n - 1);
    }

    static int firstMultiple(int of, int from) {
        for (int i = from; ; i++) {
            if (i % of == 0) {
                return i;
            }
        }
    }
}
