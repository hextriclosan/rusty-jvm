package samples.jit;

import java.util.function.IntUnaryOperator;

/**
 * Calls of the methods of an object, by {@code invokevirtual} and by {@code invokeinterface},
 * for the code of the just-in-time compiler, which calls the code of such a method by itself:
 * on objects of one class, of two, and of more classes than an instruction keeps at hand; of
 * a method that a class has from the class above it, of a default method of an interface, of
 * a private method, of a lambda, and of a method that calls itself on another object. It
 * also has what the compiler leaves to the interpreter: a call on null, with its message, a
 * synchronized method, a native one, and a method of an array.
 */
public class CallsOnAnObjectExample {
    interface Shape {
        int corners();

        String name();

        default String describe() {
            return name() + " with " + corners() + " corners";
        }
    }

    static class Circle implements Shape {
        public int corners() {
            return 0;
        }

        public String name() {
            return "a circle";
        }
    }

    static class Triangle implements Shape {
        public int corners() {
            return 3;
        }

        public String name() {
            return "a triangle";
        }
    }

    static class Square implements Shape {
        public int corners() {
            return 4;
        }

        public String name() {
            return "a square";
        }

        @Override
        public String describe() {
            return "exactly " + Shape.super.describe();
        }
    }

    static class Cube extends Square {
        @Override
        public int corners() {
            return 8;
        }

        @Override
        public String name() {
            return "a cube";
        }
    }

    static class Star implements Shape {
        private final int points;

        Star(int points) {
            this.points = points;
        }

        public int corners() {
            return twice(points);
        }

        public String name() {
            return "a star";
        }

        private int twice(int number) {
            return number * 2;
        }
    }

    static class Node {
        final long value;
        final Node next;
        private int visits;

        Node(long value, Node next) {
            this.value = value;
            this.next = next;
        }

        long sum() {
            return next == null ? value : value + next.sum();
        }

        long weighed(long weight, Node other, int more) {
            return value * weight + (other == this ? more : -more);
        }

        synchronized int visit() {
            return ++visits;
        }
    }

    public static void main(String[] args) {
        Shape[] shapes = {new Circle(), new Triangle(), new Square(), new Cube(), new Star(5)};
        // one class, then two, then all of them at one instruction
        for (int classes = 1; classes <= shapes.length; classes++) {
            System.out.println("corners of " + classes + " classes: " + corners(shapes, classes, 30));
        }
        for (Shape shape : shapes) {
            System.out.println(shape.describe());
        }

        Node list = null;
        for (int i = 1; i <= 40; i++) {
            list = new Node(i, list);
        }
        System.out.println("the sum of a list: " + list.sum());
        long weighed = 0;
        int visits = 0;
        for (Node node = list; node != null; node = node.next) {
            weighed += node.weighed(5_000_000_000L, node.value % 2 == 0 ? node : list, 3);
            visits += node.visit() + list.visit();
        }
        System.out.println("weighed: " + weighed + ", visits: " + visits);

        IntUnaryOperator plusSeven = number -> number + 7;
        IntUnaryOperator timesThree = number -> number * 3;
        System.out.println("by lambdas: " + applied(plusSeven, 20) + " " + applied(timesThree, 20));

        Object[] things = {"text", 42, new Circle(), 1.5, 'c', new int[3], list};
        System.out.println("hashes that are the same again: " + sameHashes(things, 12));
        System.out.println("texts: " + texts(things));
        System.out.println("classes: " + classes(things));

        for (int round = 0; round < 6; round++) {
            Shape shape = round % 3 == 2 ? null : shapes[round % shapes.length];
            try {
                System.out.println("round " + round + ": " + cornersOf(shape));
            } catch (NullPointerException e) {
                System.out.println("round " + round + ": " + e.getMessage());
            }
        }
        int[] numbers = {3, 1, 2};
        int[] copy = null;
        for (int round = 0; round < 5; round++) {
            copy = numbers.clone();
            copy[0] += round;
        }
        System.out.println("a copy of an array: " + copy[0] + " " + copy.length + " " + numbers[0]);
    }

    static int corners(Shape[] shapes, int classes, int rounds) {
        int corners = 0;
        for (int round = 0; round < rounds; round++) {
            corners += shapes[round % classes].corners();
        }
        return corners;
    }

    static int cornersOf(Shape shape) {
        return shape.corners() * 10 + shape.name().length();
    }

    static int applied(IntUnaryOperator operator, int rounds) {
        int number = 1;
        for (int round = 0; round < rounds; round++) {
            number = operator.applyAsInt(number) % 1_000_003;
        }
        return number;
    }

    static boolean sameHashes(Object[] things, int rounds) {
        boolean same = true;
        for (int round = 0; round < rounds; round++) {
            for (Object thing : things) {
                same &= thing.hashCode() == thing.hashCode();
            }
        }
        return same;
    }

    static String texts(Object[] things) {
        StringBuilder texts = new StringBuilder();
        for (Object thing : things) {
            String text = thing.toString();
            texts.append(text.contains("@") ? text.substring(0, text.indexOf('@')) : text).append(' ');
        }
        return texts.toString();
    }

    static String classes(Object[] things) {
        StringBuilder classes = new StringBuilder();
        for (Object thing : things) {
            classes.append(thing.getClass().getSimpleName()).append(' ');
        }
        return classes.toString();
    }
}
