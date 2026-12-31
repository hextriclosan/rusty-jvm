package samples.jit;

import java.util.function.IntUnaryOperator;

/**
 * Calls that meet objects of one class for some thousands of rounds, and of others after that: the
 * code of the method that calls was made before the others came.
 */
public class LaterClassesExample {
    abstract static class Shape {
        int asked;

        abstract int area(int size);

        /** Too large to be inside its caller. */
        long sum(int count) {
            long sum = 0;
            for (int i = 0; i < count; i++) {
                sum = sum * 31 + area(i);
            }
            asked++;
            return sum;
        }
    }

    static class Square extends Shape {
        @Override
        int area(int size) {
            return size * size;
        }
    }

    static class Line extends Shape {
        @Override
        int area(int size) {
            asked++;
            return size;
        }
    }

    static class Ring extends Shape {
        private final int width;

        Ring(int width) {
            this.width = width;
        }

        @Override
        int area(int size) {
            return 100 / (size % 50000 + width);
        }
    }

    /** One call by a class, in a method that is called often. */
    static int once(Shape shape, int size) {
        return shape.area(size) + 1;
    }

    /** One call by an interface. */
    static long apply(IntUnaryOperator operator, long sum, int with) {
        return sum + operator.applyAsInt(with);
    }

    /** A loop that is entered once: the classes come while it runs. */
    static long oneLoop(Shape[] shapes, int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            int kept = i ^ 5;
            Shape shape = shapes[i / (rounds / shapes.length)];
            sum = sum * 7 + kept + shape.area(i & 1023) + shape.sum(2);
        }
        return sum;
    }

    static long rounds(Shape shape, int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum += once(shape, i);
        }
        return sum;
    }

    static long rounds(IntUnaryOperator operator, int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum = apply(operator, sum, i);
        }
        return sum;
    }

    public static void main(String[] args) {
        Shape[] shapes = {new Square(), new Line(), new Ring(3), new Line()};
        for (Shape shape : shapes) {
            System.out.println("a call by a class: " + rounds(shape, 40000));
        }
        System.out.println("asked: " + shapes[1].asked + " " + shapes[3].asked);

        int[] of = {7};
        IntUnaryOperator[] operators = {i -> i + 1, i -> i * of[0], i -> i ^ of[0], i -> -i};
        for (IntUnaryOperator operator : operators) {
            System.out.println("a call by an interface: " + rounds(operator, 40000));
        }

        System.out.println("one loop: " + oneLoop(shapes, 120000));
        System.out.println("asked: " + shapes[0].asked + " " + shapes[1].asked + " " + shapes[2].asked);

        // the method of the class that came last throws, and null has no method
        try {
            rounds(new Ring(-39999), 40000);
        } catch (ArithmeticException e) {
            StackTraceElement[] trace = e.getStackTrace();
            System.out.println(e.getMessage() + ": " + trace[0].getMethodName() + " from "
                    + trace[1].getMethodName() + " from " + trace[2].getMethodName());
        }
        try {
            once(null, 1);
        } catch (NullPointerException e) {
            System.out.println("null: " + e.getStackTrace()[0].getMethodName());
        }
    }
}
