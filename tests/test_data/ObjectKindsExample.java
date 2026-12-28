package samples.javacore.objectkinds;

import java.lang.reflect.Array;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Instances and arrays side by side: each object is what it was made as, whatever was where it
 * is before it, and whatever asks.
 */
public class ObjectKindsExample {
    enum Colour {
        RED, GREEN
    }

    static class Point implements Cloneable {
        int x;
        long big;
        Object held;

        Point(int x, long big, Object held) {
            this.x = x;
            this.big = big;
            this.held = held;
        }

        @Override
        public Point clone() throws CloneNotSupportedException {
            return (Point) super.clone();
        }
    }

    public static void main(String[] args) throws Exception {
        whatEachIs();
        copies();
        anInstanceIsNoArray();
        afterTheDead();
        manyThreads();
    }

    static String kind(Object object) {
        Class<?> type = object.getClass();
        if (type.isArray()) {
            return "array of " + type.getComponentType().getSimpleName() + " with "
                    + Array.getLength(object);
        }
        return "instance of " + type.getSimpleName();
    }

    static void whatEachIs() {
        Runnable lambda = () -> { };
        Object[] objects = {
            new Object(), new int[3], "text", new String[2], Integer.valueOf(7), new long[0],
            new Point(1, 2L, null), new Point[4], Colour.GREEN, new Colour[1], new int[2][5],
            Point.class, new Class<?>[6], new char[] {'a', 'b'}, new Object[0][], new byte[9],
        };
        StringBuilder kinds = new StringBuilder();
        for (Object object : objects) {
            kinds.append(kind(object)).append("; ");
        }
        System.out.println("each object is what it was made as: " + kinds
                + (lambda.getClass().isArray() ? "an array" : "and a lambda is an instance"));

        int arrays = 0;
        int instances = 0;
        for (int round = 0; round < 500; round++) {
            for (Object object : objects) {
                if (object instanceof Object[] || object.getClass().isArray()) {
                    arrays++;
                } else {
                    instances++;
                }
            }
        }
        System.out.println("asked five hundred times: " + instances + " instances, " + arrays
                + " arrays, and the array of them is an " + kind(objects));
    }

    static void copies() throws Exception {
        Point point = new Point(5, 1L << 40, "held");
        Point copied = point.clone();
        copied.x = 6;
        int[] ints = {1, 2, 3};
        int[] copiedInts = ints.clone();
        copiedInts[0] = 9;
        String[][] rows = {{"a", "b"}, {"c"}};
        String[][] copiedRows = rows.clone();
        copiedRows[1] = new String[] {"z"};
        copiedRows[0][0] = "shared";
        System.out.println("a copy is of the kind of what it copies: " + kind(copied) + " "
                + point.x + " " + copied.x + " " + copied.big + " " + (copied.held == point.held)
                + ", " + kind(copiedInts) + " " + ints[0] + " " + copiedInts[0] + " "
                + copiedInts[2] + ", " + kind(copiedRows) + " " + rows[1][0] + " "
                + copiedRows[1][0] + " " + rows[0][0] + ", each its own: " + (copied != point)
                + " " + (copiedInts != ints) + " " + (copiedRows != rows));
    }

    static void anInstanceIsNoArray() {
        List<String> log = new ArrayList<>();
        try {
            log.add("length " + Array.getLength(new Object()));
        } catch (IllegalArgumentException e) {
            log.add("no length: " + e.getMessage());
        }
        try {
            log.add("length " + Array.getLength(new Point(1, 2, null)));
        } catch (IllegalArgumentException e) {
            log.add("no length: " + e.getMessage());
        }
        log.add("length " + Array.getLength(new Point[3]));
        Object instance = new Point(1, 2, null);
        Object array = new Point[1];
        log.add((instance instanceof Point[]) + " " + (array instanceof Point[]) + " "
                + (instance instanceof Point) + " " + (array instanceof Point) + " "
                + (array instanceof Cloneable) + " " + (instance instanceof Object));
        try {
            Point[] cast = (Point[]) instance;
            log.add("cast " + cast.length);
        } catch (ClassCastException e) {
            log.add("no cast to an array");
        }
        try {
            Point cast = (Point) array;
            log.add("cast " + cast.x);
        } catch (ClassCastException e) {
            log.add("no cast to an instance");
        }
        System.out.println("an instance is no array, and an array no instance of its elements: "
                + log);
    }

    /** Makes instances and arrays in turn, and holds every tenth: the rest is for the collector. */
    static long churn(int rounds, int seed, boolean collect) {
        List<Object> held = new ArrayList<>();
        for (int round = 0; round < rounds; round++) {
            for (int i = 0; i < 400; i++) {
                Object made;
                switch ((i + round) % 4) {
                    case 0: made = new Point(i + seed, round, null); break;
                    case 1: made = new int[] {i + seed, round}; break;
                    case 2: made = new Point(i + seed, round, new long[] {i}); break;
                    default: made = new Object[] {new Point(i + seed, round, null), "text"}; break;
                }
                if (i % 10 == round % 10) {
                    held.add(made);
                }
            }
            if (collect) {
                // the dead give their places to what the next round makes, of either kind
                System.gc();
            }
        }
        long sum = 0;
        for (Object object : held) {
            if (object instanceof Point) {
                Point point = (Point) object;
                sum += point.x + point.big;
                if (point.held != null) {
                    sum += ((long[]) point.held)[0] + ((long[]) point.held).length;
                }
            } else if (object instanceof int[]) {
                int[] ints = (int[]) object;
                sum += ints[0] + ints[1] + 10L * ints.length;
            } else {
                Object[] pair = (Object[]) object;
                sum += ((Point) pair[0]).x + ((String) pair[1]).length() + 100L * pair.length;
            }
        }
        return sum + 1_000_000L * held.size();
    }

    static void afterTheDead() {
        System.out.println("what is held is what it was, after the dead around it went: "
                + churn(12, 0, true));
    }

    static void manyThreads() throws Exception {
        CountDownLatch go = new CountDownLatch(1);
        AtomicLong sum = new AtomicLong();
        Thread[] threads = new Thread[6];
        for (int number = 0; number < threads.length; number++) {
            int seed = number;
            threads[number] = new Thread(() -> {
                try {
                    go.await();
                } catch (InterruptedException e) {
                    throw new IllegalStateException(e);
                }
                sum.addAndGet(churn(6, seed, false));
            });
            threads[number].start();
        }
        go.countDown();
        // the collector takes the dead of all of them, while they make more
        for (int i = 0; i < 3; i++) {
            System.gc();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        System.out.println("six threads making both kinds while the heap is collected: "
                + sum.get());
    }
}
