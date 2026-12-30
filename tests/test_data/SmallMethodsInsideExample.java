package samples.jit;

/**
 * Small methods that the just-in-time compiler has inside the code of their callers, where a
 * call of them is no call: static methods of one run of instructions, with arguments and
 * results of each type, one that writes a field, the constructor of {@code Object} below
 * another constructor, and the method of a superclass. Some of them throw: the exception
 * has their frame in its stack trace all the same.
 */
public class SmallMethodsInsideExample {
    static class Shape {
        final int corners;
        long uses;

        Shape(int corners) {
            this.corners = corners;
        }

        int twiceTheCorners() {
            return corners * 2;
        }
    }

    static class Square extends Shape {
        Square() {
            super(4);
        }

        @Override
        int twiceTheCorners() {
            // the method of the superclass, which reads a field
            return super.twiceTheCorners() + 100;
        }
    }

    static int counter;

    public static void main(String[] args) {
        System.out.println("numbers: " + numbers(3000));
        System.out.println("objects: " + objects(3000));
        System.out.println("fields: " + fields(3000) + " " + counter);
        System.out.println("thrown: " + thrown(400));
    }

    static int twice(int number) {
        return number * 2;
    }

    static long mix(int a, long b, int c) {
        return a * b - c;
    }

    static double half(double whole, float more) {
        return whole / 2 + more;
    }

    static Object same(Object object) {
        return object;
    }

    static void nothing() {
    }

    // it writes, last
    static void count(int by) {
        counter += by;
    }

    static void use(Shape shape, long times) {
        shape.uses += times;
    }

    static int at(int[] numbers, int index) {
        return numbers[index];
    }

    static int divide(int a, int b) {
        return a / b;
    }

    // with a branch: this one is called
    static boolean isSmall(int number) {
        return number < 1000;
    }

    static long numbers(int count) {
        long sum = 0;
        double parts = 0;
        for (int i = 0; i < count; i++) {
            sum += twice(i) + mix(i, sum & 1023, 3) + (isSmall(i) ? 1 : 0);
            parts += half(i, 0.25f);
            nothing();
        }
        return sum + (long) parts;
    }

    static long objects(int count) {
        long sum = 0;
        Object kept = null;
        for (int i = 0; i < count; i++) {
            Shape shape = i % 2 == 0 ? new Square() : new Shape(i % 7);
            sum += shape.twiceTheCorners();
            if (same(shape) == shape) {
                kept = same(kept == null ? shape : kept);
            }
        }
        return sum + ((Shape) kept).corners;
    }

    static long fields(int count) {
        Shape shape = new Shape(3);
        for (int i = 0; i < count; i++) {
            count(i % 3);
            use(shape, i);
        }
        return shape.uses;
    }

    // A small method throws, once of each kind, when the loop has run long: its frame is the
    // first of the stack trace.
    static String thrown(int count) {
        long sum = 0;
        String byZero = "";
        String noElement = "";
        String noObject = "";
        int[] numbers = new int[8];
        Shape shape = new Shape(5);
        for (int i = 0; i < count; i++) {
            try {
                sum += i + divide(1000, i == 250 ? 0 : i % 5 + 1);
            } catch (ArithmeticException e) {
                byZero = e.getMessage() + " in " + where(e);
            }
            try {
                sum += i + at(numbers, i == 251 ? 8 : i % 8);
            } catch (ArrayIndexOutOfBoundsException e) {
                noElement = e.getMessage() + " in " + where(e);
            }
            try {
                use(i == 252 ? null : shape, 2);
            } catch (NullPointerException e) {
                noObject = e.getMessage() + " in " + where(e);
            }
        }
        return sum + " " + shape.uses + " | " + byZero + " | " + noElement + " | " + noObject;
    }

    // the two frames on top of where it was thrown
    static String where(Throwable thrown) {
        StackTraceElement[] trace = thrown.getStackTrace();
        return trace[0].getMethodName() + ":" + trace[0].getLineNumber()
                + " from " + trace[1].getMethodName() + ":" + trace[1].getLineNumber();
    }
}
