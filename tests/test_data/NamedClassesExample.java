package samples.javacore.namedclasses;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * What {@code new}, {@code checkcast} and {@code instanceof} do with the class they name, when
 * one instruction runs many times: the class is found once, and what is found is gone by after.
 */
public class NamedClassesExample {
    static final List<String> LOG = new ArrayList<>();

    /**
     * Counted down by the threads that are about to make an instance of {@link Slow} while it is
     * initialized. It is not a field of that class: they would wait for the initializer to get
     * at it, and the initializer for them.
     */
    static final CountDownLatch OTHERS_STARTED = new CountDownLatch(7);

    static class Point {
        int x;
        int untouched;
        long big;
        Object held;

        Point(int x) {
            this.x = x;
        }
    }

    static class Counted {
        static int made;

        static {
            LOG.add("Counted initialized");
        }

        Counted() {
            made++;
        }
    }

    /** Makes instances of itself while it is initialized. */
    static class Self {
        static final Self FIRST = new Self(1);
        static int sum;

        static {
            for (int i = 2; i <= 4; i++) {
                sum += new Self(i).value;
            }
        }

        final int value;

        Self(int value) {
            this.value = value;
        }
    }

    /** Its initializer waits until the other threads are about to make instances of it. */
    static class Slow {
        static int left;

        static {
            try {
                OTHERS_STARTED.await();
                Thread.sleep(50);
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
            left = 43;
        }

        final int seen = left;
    }

    static class Failing {
        static final int VALUE = Integer.parseInt("not a number");
    }

    /** Named by a cast and by an instance test before an instance of it is made. */
    static class Lazy {
        static {
            LOG.add("Lazy initialized");
        }
    }

    interface Shape {
        int area();
    }

    static class Square implements Shape {
        public int area() {
            return 4;
        }
    }

    static class Cube extends Square {
        public int area() {
            return 24;
        }
    }

    enum Unit implements Shape {
        ONE;

        public int area() {
            return 1;
        }
    }

    public static void main(String[] args) throws Exception {
        instancesOfOneInstruction();
        initializedByTheFirstInstance();
        madeByTheInitializerOfTheirClass();
        madeWhileTheirClassIsInitialized();
        ofAClassThatFailedToInitialize();
        castsByOneInstruction();
        instanceTestsByOneInstruction();
        arraysCast();
        nullCast();
        namedBeforeItIsMade();
        byEightThreads();
    }

    static void instancesOfOneInstruction() {
        long sum = 0;
        int notFresh = 0;
        Point last = null;
        for (int i = 0; i < 2000; i++) {
            Point point = new Point(i);
            if (point.untouched != 0 || point.big != 0 || point.held != null || point == last) {
                notFresh++;
            }
            point.untouched = i;
            point.big = -1;
            point.held = last;
            sum += point.x;
            last = point;
        }
        System.out.println("an instruction makes two thousand instances: " + sum
                + ", each with fields of its own: " + (notFresh == 0));
    }

    static void initializedByTheFirstInstance() {
        LOG.add("before the first");
        for (int i = 0; i < 5; i++) {
            new Counted();
        }
        LOG.add("after the fifth");
        System.out.println("the class is initialized by the first: " + LOG + ", made " + Counted.made);
        LOG.clear();
    }

    static void madeByTheInitializerOfTheirClass() {
        int sum = 0;
        for (int i = 5; i <= 7; i++) {
            sum += new Self(i).value;
        }
        System.out.println("instances made by the initializer of their class: " + Self.FIRST.value + " " + Self.sum
                + ", and after it: " + sum);
    }

    static void madeWhileTheirClassIsInitialized() throws Exception {
        AtomicInteger sawWhatItLeft = new AtomicInteger();
        Thread[] threads = new Thread[8];
        for (int i = 0; i < threads.length; i++) {
            boolean first = i == 0;
            threads[i] = new Thread(() -> {
                if (!first) {
                    OTHERS_STARTED.countDown();
                }
                for (int j = 0; j < 3; j++) {
                    if (new Slow().seen == 43) {
                        sawWhatItLeft.incrementAndGet();
                    }
                }
            });
        }
        // the first one gets to the initializer before the others are started
        threads[0].start();
        Thread.sleep(50);
        for (int i = 1; i < threads.length; i++) {
            threads[i].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        System.out.println("instances made while their class is initialized: of 24, " + sawWhatItLeft.get()
                + " saw what the initializer left");
    }

    static void ofAClassThatFailedToInitialize() {
        StringBuilder thrown = new StringBuilder();
        for (int i = 0; i < 3; i++) {
            try {
                new Failing();
                thrown.append(" none");
            } catch (Throwable e) {
                thrown.append(' ').append(e.getClass().getSimpleName());
            }
        }
        System.out.println("an instance of a class that failed to initialize:" + thrown);
    }

    static Object[] objects() {
        return new Object[] {
            new Square(), new Cube(), Unit.ONE, "text", 7, new int[1], new Square[1], new Object(),
            (Shape) () -> 9, new ArrayList<String>(), 2.5
        };
    }

    static void castsByOneInstruction() {
        Object[] objects = objects();
        int area = 0;
        int refused = 0;
        String message = "";
        for (int round = 0; round < 200; round++) {
            for (Object object : objects) {
                try {
                    area += ((Shape) object).area();
                } catch (ClassCastException e) {
                    refused++;
                    message = e.getMessage();
                }
            }
        }
        // only the squares, by a cast to a class
        int squares = 0;
        for (int round = 0; round < 200; round++) {
            for (Object object : objects) {
                try {
                    squares += ((Square) object).area();
                } catch (ClassCastException e) {
                    refused++;
                }
            }
        }
        System.out.println("an instruction casts objects of eleven classes: " + area + " " + squares
                + ", refused " + refused);
        System.out.println("the last it refused: " + message);
    }

    static void instanceTestsByOneInstruction() {
        Object[] objects = objects();
        StringBuilder first = new StringBuilder();
        int shapes = 0;
        int squares = 0;
        int comparables = 0;
        for (int round = 0; round < 200; round++) {
            for (Object object : objects) {
                boolean shape = object instanceof Shape;
                if (round == 0) {
                    first.append(shape ? 'y' : 'n');
                }
                if (shape) {
                    shapes++;
                }
                if (object instanceof Square) {
                    squares++;
                }
                if (object instanceof Comparable) {
                    comparables++;
                }
            }
        }
        System.out.println("an instruction tests objects of eleven classes: " + first + " " + shapes + " "
                + squares + " " + comparables);
    }

    static void arraysCast() {
        Object[] arrays = {
            new String[] {"a"}, new Integer[] {1}, new int[] {1}, new Object[] {"o"}, new Square[2][2],
            new Cube[1], new long[0][0]
        };
        StringBuilder told = new StringBuilder();
        for (int round = 0; round < 100; round++) {
            for (Object array : arrays) {
                char is = array instanceof Object[] ? 'O' : '-';
                char shapes = array instanceof Shape[] ? 'S' : '-';
                char numbers = array instanceof Number[] ? 'N' : '-';
                char ints = array instanceof int[] ? 'I' : '-';
                char nested = array instanceof Object[][] ? '2' : '-';
                if (round == 99) {
                    told.append(' ').append(is).append(shapes).append(numbers).append(ints).append(nested);
                }
            }
        }
        int length = 0;
        int refused = 0;
        for (Object array : arrays) {
            try {
                length += ((Object[]) array).length;
            } catch (ClassCastException e) {
                refused++;
            }
        }
        System.out.println("arrays, as arrays of objects, shapes, numbers, ints and arrays:" + told
                + ", cast: " + length + ", refused " + refused);
    }

    static void nullCast() {
        Object nothing = null;
        int tested = 0;
        for (int i = 0; i < 1000; i++) {
            Square square = (Square) nothing;
            if (square == null && !(nothing instanceof Square)) {
                tested++;
            }
        }
        System.out.println("null is cast, and is an instance of nothing: " + tested);
    }

    static void namedBeforeItIsMade() {
        Object[] objects = {"text", null, new Object()};
        int lazy = 0;
        for (Object object : objects) {
            if (object instanceof Lazy) {
                lazy++;
            }
            try {
                Lazy cast = (Lazy) object;
                if (cast != null) {
                    lazy++;
                }
            } catch (ClassCastException e) {
                LOG.add("refused");
            }
        }
        LOG.add("tested and cast, found " + lazy);
        Object made = new Lazy();
        LOG.add("made");
        if (made instanceof Lazy && ((Lazy) made) == made) {
            LOG.add("it is one");
        }
        System.out.println("a class named before an instance of it is made: " + LOG);
        LOG.clear();
    }

    static void byEightThreads() throws Exception {
        Object[] objects = objects();
        long[] sums = new long[8];
        Thread[] threads = new Thread[8];
        for (int t = 0; t < threads.length; t++) {
            int number = t;
            threads[t] = new Thread(() -> {
                long sum = 0;
                for (int i = 0; i < 3000; i++) {
                    Object object = objects[(i + number) % objects.length];
                    if (object instanceof Shape) {
                        sum += ((Shape) object).area();
                    }
                    if (object instanceof Number) {
                        sum += ((Number) object).intValue();
                    }
                    sum += new Point(i).x;
                }
                sums[number] = sum;
            });
            threads[t].start();
        }
        long total = 0;
        for (int t = 0; t < threads.length; t++) {
            threads[t].join();
            total += sums[t];
        }
        System.out.println("eight threads making, testing and casting at once: " + total);
    }
}
