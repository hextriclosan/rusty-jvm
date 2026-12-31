package samples.jit;

import java.util.Objects;

/**
 * Small methods with branches, casts, calls on objects and rare ways that throw, called in loops
 * that get hot, and then with what takes the rare way. A method that throws, or that an object of a
 * new class calls another method of, has written nothing twice and nothing too early.
 */
public class MethodsWithBranchesInsideExample {
    static int written;

    interface Shape {
        int corners();

        default int cornersAndOne() {
            return corners() + 1;
        }
    }

    record Triangle(int size) implements Shape {
        @Override
        public int corners() {
            return size > 0 ? 3 : 0;
        }
    }

    record Square(int size) implements Shape {
        @Override
        public int corners() {
            return 4;
        }
    }

    record Star(int points) implements Shape {
        @Override
        public int corners() {
            written++;
            return points * 2;
        }
    }

    static class Point {
        int x;
        long y;
        String name;

        Point(int x, long y, String name) {
            this.x = x;
            this.y = y;
            this.name = name;
        }

        Point setX(int x) {
            this.x = x;
            return this;
        }

        Point setY(long y) {
            this.y = y;
            return this;
        }

        Point set(int x, long y) {
            return setX(x).setY(y);
        }

        /** Makes its name the first time. */
        String named() {
            if (name == null) {
                name = "at " + x;
            }
            return name;
        }
    }

    static class Moving extends Point {
        int moves;

        Moving(int x, long y) {
            super(x, y, "moving");
            moves = 1;
        }

        @Override
        Point setX(int x) {
            moves++;
            return super.setX(x);
        }
    }

    public static void main(String[] args) {
        for (int round = 0; round < 3; round++) {
            System.out.println(numbers(4000) + " " + kinds(4000) + " " + objects(4000) + " " + shapes(4000));
        }
        System.out.println(texts(3000));
        System.out.println(thrown(3000));
        System.out.println(lateClass());
        System.out.println("written: " + written);
    }

    private static long clamp(long value, long low, long high) {
        long result = value;
        if (value < low) {
            result = low;
        } else if (value > high) {
            result = high;
        }
        return result;
    }

    private static double larger(double a, double b) {
        return a >= b ? a : b;
    }

    private static int days(int month) {
        switch (month) {
            case 2:
                return 28;
            case 4, 6, 9, 11:
                return 30;
            default:
                return 31;
        }
    }

    /** The same local is a number on one way and a string on the other. */
    private static int length(Object value) {
        if (value instanceof Integer) {
            int number = (Integer) value;
            return number & 7;
        }
        String text = (String) value;
        return text.length();
    }

    private static long numbers(int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum += clamp(i - 2000L, -1000, 1500) + (long) larger(i, 100.5) + days(i % 12 + 1)
                    + Math.max(i, 7) + Math.min(i * 3L, 5000L) + Math.abs(5 - i);
        }
        return sum;
    }

    /** The text is in a local on one way only, and the two ways meet with a string. */
    private static String textOf(Object value) {
        String text;
        return value == null || (text = value.toString()) == null ? "null" : text;
    }

    private static String texts(int rounds) {
        int length = textOf(null).length();
        for (int i = 0; i < rounds; i++) {
            length += (textOf("a") + textOf("bc")).length();
        }
        return length + textOf("x") + textOf(3) + textOf(null) + textOf(new int[0]).substring(0, 2);
    }

    private static long kinds(int rounds) {
        Object[] values = {1, "two", 3, "three", "", 100000};
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum = sum * 3 + length(values[i % values.length]);
        }
        return sum;
    }

    private static long objects(int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            Point point = new Point(i, i * 2L, i % 3 == 0 ? null : "p");
            point.set(i + 1, i - 1L);
            sum += point.x + point.y + point.named().length() + Objects.requireNonNull(point.name).length();
            Moving moving = new Moving(i, 1);
            moving.set(3, i);
            sum += moving.moves + moving.x + moving.y;
        }
        return sum;
    }

    private static long shapes(int rounds) {
        Shape[] shapes = {new Triangle(1), new Square(2), new Triangle(0)};
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum += shapes[i % 3].cornersAndOne() * (i % 5);
        }
        return sum;
    }

    /** Checks its argument, and writes that it did. */
    private static int checked(int[] numbers, int index) {
        if (index < 0) {
            throw new IllegalArgumentException("below zero: " + index);
        }
        int number = numbers[index];
        written = written + 1;
        return number;
    }

    private static int nameLength(Object holder) {
        Point point = (Point) holder;
        return point.name.length();
    }

    private static int share(int of, int among) {
        return among == 100 ? 0 : of / among;
    }

    private static String thrown(int rounds) {
        int[] numbers = {5, 6, 7, 8};
        Point point = new Point(1, 2, "four");
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum += checked(numbers, i % 4) + nameLength(point) + share(i, i % 7 + 1);
        }
        StringBuilder told = new StringBuilder("sum: " + sum + " " + written);
        for (int kind = 0; kind < 7; kind++) {
            for (int again = 0; again < 2; again++) {
                try {
                    sum += oneOf(kind, numbers, point);
                    told.append("\nnothing thrown");
                } catch (RuntimeException e) {
                    StackTraceElement[] trace = e.getStackTrace();
                    told.append("\n").append(e.getClass().getSimpleName()).append(": ").append(message(e));
                    for (StackTraceElement element : trace) {
                        if (element.getClassName().startsWith("samples")) {
                            told.append(" | ").append(element.getMethodName()).append(":").append(element.getLineNumber());
                        }
                    }
                }
            }
        }
        return told.append("\n").append(sum).append(" ").append(written).toString();
    }

    private static String message(RuntimeException e) {
        String message = String.valueOf(e.getMessage());
        return message.split(" \\(| because ")[0];
    }

    private static int oneOf(int kind, int[] numbers, Point point) {
        int sum = 0;
        for (int i = 0; i < 300; i++) {
            boolean last = i == 299;
            sum += switch (kind) {
                case 0 -> checked(numbers, last ? -1 : 1);
                case 1 -> checked(numbers, last ? 4 : 2);
                case 2 -> checked(last ? null : numbers, 3);
                case 3 -> nameLength(last ? "no point" : point);
                case 4 -> nameLength(last ? null : point);
                case 5 -> nameLength(last ? new Point(1, 1, null) : point);
                default -> share(i, last ? 0 : 3);
            };
        }
        return sum;
    }

    /** The calls have met two classes, and then meet a third and a fourth. */
    private static String lateClass() {
        int before = written;
        long sum = 0;
        for (int i = 0; i < 4000; i++) {
            Shape shape = i < 3000 ? (i % 2 == 0 ? new Triangle(i) : new Square(i))
                    : (i % 2 == 0 ? new Star(i % 9) : () -> 7);
            sum += shape.cornersAndOne();
        }
        return "late: " + sum + " " + (written - before);
    }
}
