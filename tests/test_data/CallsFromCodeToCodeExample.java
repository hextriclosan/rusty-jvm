package samples.jit;

/**
 * Calls of static methods, of constructors and of private and inherited methods, for the code
 * of the just-in-time compiler, which calls the code of such a method by itself: with
 * arguments and results of every type, in a recursion, with an exception that is thrown
 * three calls down and caught at the top, with a recursion that has no end, and with methods
 * that the compiler leaves to the interpreter: a synchronized one, a native one, and one of a
 * class that is not initialized when its caller is compiled. Each method is called many
 * times, so that it has code after its first calls.
 */
public class CallsFromCodeToCodeExample {
    static class Shape {
        private final String name;
        private final long corners;

        Shape(String name, long corners) {
            this.name = name;
            this.corners = corners;
        }

        String describe() {
            return name + " with " + corners + " corners";
        }

        private long twice() {
            return corners * 2;
        }

        long fourTimes() {
            return twice() + twice();
        }
    }

    static class Square extends Shape {
        private final double side;

        Square(double side) {
            super("a square", 4);
            this.side = side;
        }

        @Override
        String describe() {
            return super.describe() + " and an area of " + area(side);
        }

        private static double area(double side) {
            return side * side;
        }
    }

    static class Late {
        static {
            System.out.println("Late is initialized");
        }

        static int touch(int value) {
            return value + 1000;
        }
    }

    static int counter;

    public static void main(String[] args) {
        long sum = 0;
        for (int round = 0; round < 12; round++) {
            sum += ints(round, round + 1, round + 2);
            sum += longs(round, 5_000_000_000L, round);
            sum += (long) doubles(round * 0.5, 1.25f, round);
            sum += text(round, "round").length();
            sum += fib(round);
            sum += sumTo(round * 10);
            sum += locked(round);
            sum += Math.abs(-round);
            if (round == 9) {
                sum += Late.touch(round);
            }
        }
        System.out.println("the sum of the rounds: " + sum);
        System.out.println("the calls of the locked method: " + counter);

        for (int side = 1; side <= 4; side++) {
            Shape shape = side % 2 == 0 ? new Square(side) : new Shape("a shape", side);
            System.out.println(shape.describe() + ": " + shape.fourTimes());
        }

        for (int round = 0; round < 4; round++) {
            try {
                first(round);
            } catch (IllegalStateException e) {
                System.out.println("caught: " + e.getMessage());
                for (StackTraceElement at : e.getStackTrace()) {
                    System.out.println("    at " + at.getMethodName() + ":" + at.getLineNumber());
                }
            }
        }

        int caught = 0;
        for (int round = 0; round < 3; round++) {
            try {
                noEnd(round);
            } catch (StackOverflowError e) {
                caught++;
            }
        }
        System.out.println("a recursion with no end was stopped " + caught + " times");
        System.out.println("and the program goes on: " + fib(15) + " " + sumTo(1000));

        int thrown = 0;
        for (int round = 0; round < 20; round++) {
            try {
                thrown += failsWhenOdd(round);
            } catch (ArithmeticException e) {
                thrown += 100;
            }
        }
        System.out.println("a method that throws at every second call: " + thrown);
    }

    static int ints(int a, int b, int c) {
        return a * 100 + b * 10 + c;
    }

    static long longs(int a, long b, int c) {
        return a + b - c * 2L;
    }

    static double doubles(double a, float b, int c) {
        return a * b + c;
    }

    static String text(int number, String word) {
        return word + " " + number;
    }

    static int fib(int n) {
        return n < 2 ? n : fib(n - 1) + fib(n - 2);
    }

    static long sumTo(int n) {
        return n == 0 ? 0 : n + sumTo(n - 1);
    }

    static synchronized int locked(int value) {
        counter++;
        return value * 3;
    }

    static void first(int round) {
        second(round);
    }

    static void second(int round) {
        third(round);
    }

    static void third(int round) {
        throw new IllegalStateException("thrown in round " + round);
    }

    static int noEnd(int depth) {
        return noEnd(depth + 1) + 1;
    }

    static int failsWhenOdd(int value) {
        return 10 / (1 - value % 2);
    }
}
