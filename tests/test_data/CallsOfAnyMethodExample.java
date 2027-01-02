package samples.jit;

import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.IntStream;

/**
 * One call each, run on objects of many classes that each have a method of their own: with few locals
 * and with many, with a {@code long} and a {@code double} as arguments and as the result, with a
 * method that throws, one that is {@code synchronized}, one that is native, and one that calls
 * itself through the same call until the stack is full.
 */
public class CallsOfAnyMethodExample {
    private static final int ROUNDS = 30_000;

    interface Shape {
        long size(int a, long b, double c);
    }

    /** No local but the arguments. */
    record Plain(int by) implements Shape {
        public long size(int a, long b, double c) {
            return a + b + (long) c + by;
        }
    }

    /** One local more. */
    record One(int by) implements Shape {
        public long size(int a, long b, double c) {
            long sum = a * 3L;
            return sum + b - (long) c + by;
        }
    }

    /** More locals than a call clears one by one, some of them references. */
    record Many(int by) implements Shape {
        public long size(int a, long b, double c) {
            long l0 = a, l1 = l0 + 1, l2 = l1 + b, l3 = l2 ^ l0, l4 = l3 + 7, l5 = l4 - b, l6 = l5 + by, l7 = l6 * 3;
            String text = a % 1000 == 0 ? new StringBuilder("text").append(a).toString() : "none";
            Object[] array = {text, this};
            double d0 = c, d1 = d0 + 1, d2 = d1 * 2;
            int last = array.length + text.length();
            return l0 + l1 + l2 + l3 + l4 + l5 + l6 + l7 + (long) d2 + last;
        }
    }

    /** A loop: it is not inside its caller. */
    record Loop(int by) implements Shape {
        public long size(int a, long b, double c) {
            long sum = by;
            for (int i = 0; i < a % 7; i++) {
                sum = sum * 31 + b + i;
            }
            return sum;
        }
    }

    /** It throws now and then. */
    record Throws(int by) implements Shape {
        public long size(int a, long b, double c) {
            if (a % 97 == 0) {
                throw new IllegalStateException("for " + a);
            }
            return by / (a % 89);
        }
    }

    /** It holds a monitor. */
    static final class Locked implements Shape {
        private long calls;

        public synchronized long size(int a, long b, double c) {
            return ++calls + a;
        }
    }

    /** It makes objects, so a collection can come. */
    record Makes(int by) implements Shape {
        public long size(int a, long b, double c) {
            int[] made = new int[64 + a % 8];
            made[a % 64] = a;
            List<Integer> list = new ArrayList<>();
            list.add(made[a % 64]);
            return list.get(0) + made.length;
        }
    }

    /** It is called by the call that it makes. */
    record Nested(Shape inner) implements Shape {
        public long size(int a, long b, double c) {
            return call(inner, a, b + 1, c) + 1;
        }
    }

    static final class Endless implements Shape {
        int deep;

        public long size(int a, long b, double c) {
            deep++;
            return call(this, a, b, c) + 1;
        }
    }

    static long call(Shape shape, int a, long b, double c) {
        return shape.size(a, b, c);
    }

    public static void main(String[] args) {
        eachKind();
        endless();
        natives();
        afterACollection();
        streams();
        newClassesForLong();
    }

    private static void eachKind() {
        Shape[] shapes = {new Plain(1), new One(2), new Many(3), new Loop(4), new Throws(5), new Locked(), new Makes(6),
            new Nested(new Plain(7)), new Nested(new Throws(8)), new Nested(new Nested(new Many(9))), null};
        long[] sums = new long[shapes.length];
        int thrown = 0;
        int nulls = 0;
        for (int i = 0; i < ROUNDS; i++) {
            int which = i % shapes.length;
            try {
                sums[which] += call(shapes[which], i, (long) i << 20, i / 4.0);
            } catch (IllegalStateException | ArithmeticException e) {
                thrown += e.getMessage().length();
            } catch (NullPointerException e) {
                nulls++;
            }
        }
        for (int i = 0; i < shapes.length; i++) {
            System.out.println((shapes[i] == null ? "null" : shapes[i].getClass().getSimpleName()) + " " + sums[i]);
        }
        System.out.println("thrown " + thrown + ", nulls " + nulls);
    }

    private static void endless() {
        int filled = 0;
        for (int i = 0; i < 3; i++) {
            Endless shape = new Endless();
            try {
                call(shape, 1, 2, 3);
            } catch (StackOverflowError e) {
                filled += shape.deep > 1_000 ? 1 : 0;
            }
        }
        System.out.println("the stack was full " + filled + " times");
        System.out.println("and is not now: " + call(new Nested(new Plain(1)), 1, 2, 3));
    }

    /** {@code hashCode} is native for some of these, and is their own for others. */
    private static void natives() {
        Object[] objects = {new Object(), "text", 17, 3L, new Plain(4), new int[0], List.of(1, 2), 'c', true, new Locked()};
        int[] first = new int[objects.length];
        int same = 0;
        long told = 0;
        for (int i = 0; i < ROUNDS; i++) {
            int which = i % objects.length;
            int hash = objects[which].hashCode();
            if (i < objects.length) {
                first[which] = hash;
            }
            same += hash == first[which] ? 1 : 0;
            told += which == 0 || which == 5 || which == 9 ? 0 : hash;
        }
        System.out.println("hash codes " + same + " " + told);
    }

    private static void afterACollection() {
        Shape[] shapes = {new Makes(1), new Many(2), new One(3), new Plain(4), new Loop(5)};
        long sum = 0;
        for (int round = 0; round < 5; round++) {
            System.gc();
            for (int i = 0; i < 2_000; i++) {
                sum += call(shapes[i % shapes.length], i, i, i);
            }
        }
        System.out.println("after collections " + sum);
    }

    private static void streams() {
        List<Function<Integer, Integer>> steps = List.of(x -> x + 1, x -> x * 2, x -> x - 3, x -> x ^ 5, x -> x / 2, x -> -x,
            x -> x << 1, x -> x % 1000);
        long sum = 0;
        for (int i = 0; i < 300; i++) {
            Function<Integer, Integer> step = steps.get(i % steps.size());
            Function<Integer, Integer> then = steps.get(i * 3 % steps.size());
            List<Integer> made = IntStream.range(0, 20).boxed().map(step).map(then).filter(x -> x % 3 != 0)
                .collect(Collectors.toList());
            for (int each : made) {
                sum = sum * 7 + each;
            }
        }
        System.out.println("streams " + sum);
    }

    /** The call goes on to meet classes long after it was compiled. */
    private static void newClassesForLong() {
        List<Shape> shapes = new ArrayList<>();
        long sum = 0;
        List<Shape> late = List.of(new Plain(1), new One(1), new Loop(1), (a, b, c) -> a, (a, b, c) -> b, (a, b, c) -> (long) c,
            (a, b, c) -> a + b, (a, b, c) -> a - b, (a, b, c) -> b * 3, (a, b, c) -> a ^ b, (a, b, c) -> a | 1L);
        for (Shape shape : late) {
            shapes.add(shape);
            for (int i = 0; i < 5_000; i++) {
                sum += call(shapes.get(i % shapes.size()), i, i * 2L, i * 0.5);
            }
        }
        System.out.println("classes that came late " + sum);
    }
}
