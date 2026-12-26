package samples.javacore.calltargets;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.util.function.IntUnaryOperator;

/**
 * What an instruction calls, when it runs many times over. One instruction calls on objects of
 * one class, of two and of many, in turn and all at once from several threads; one name is
 * called by as the method of the class above and as the method of the object; a static method is
 * called by the initializer of its class and, meanwhile, by other threads; a method is called on
 * null, throws, and takes its arguments in one chunk and in two.
 */
public class CallTargetsExample {
    interface Shape {
        int area(int side);

        /** What an enum has its own of, from the class above it. */
        default String name() {
            return "a shape";
        }
    }

    static class Square implements Shape {
        public int area(int side) {
            return side * side;
        }

        @Override
        public String name() {
            return "a square";
        }
    }

    static class Line implements Shape {
        public int area(int side) {
            return side;
        }
    }

    static class Dot implements Shape {
        public int area(int side) {
            return 1;
        }

        @Override
        public String name() {
            return "a dot";
        }
    }

    enum Fixed implements Shape {
        UNIT {
            public int area(int side) {
                return 1;
            }
        },
        DOUBLE {
            public int area(int side) {
                return 2 * side;
            }
        }
    }

    abstract static class Solid implements Shape {
        abstract int faces();

        public int area(int side) {
            return faces() * side * side;
        }
    }

    static class Cube extends Solid {
        int faces() {
            return 6;
        }

        @Override
        public String name() {
            return "a cube";
        }
    }

    static class Pyramid extends Solid {
        int faces() {
            return 5;
        }

        @Override
        public int area(int side) {
            return super.area(side) - 1;
        }

        /** One name twice: the method of the class above, and the method of the object. */
        int both(Solid other, int side) {
            return super.area(side) * 1000 + other.area(side);
        }
    }

    /** The one instruction that calls on whatever it is given. */
    static long areas(Shape[] shapes, int rounds) {
        long total = 0;
        for (int round = 0; round < rounds; round++) {
            for (Shape shape : shapes) {
                total += shape.area(round & 7);
            }
        }
        return total;
    }

    static String names(Shape[] shapes) {
        StringBuilder names = new StringBuilder();
        for (Shape shape : shapes) {
            names.append(names.length() == 0 ? "" : ", ").append(shape.name());
        }
        return names.toString();
    }

    static Shape[] manyShapes() {
        Shape anonymous = new Shape() {
            public int area(int side) {
                return side + 100;
            }
        };
        return new Shape[] {
            new Square(), new Line(), new Dot(), Fixed.UNIT, Fixed.DOUBLE, new Cube(), new Pyramid(),
            anonymous, side -> side + 3, side -> side * 7, side -> -side,
        };
    }

    static void onObjectsOfManyClasses() {
        Shape[] many = manyShapes();
        Shape[] one = {many[0]};
        Shape[] two = {many[1], many[2]};
        System.out.println("an instruction calls on one class: " + areas(one, 100)
                + ", on two: " + areas(two, 100)
                + ", on eleven: " + areas(many, 100));
        // and again, when it has seen them all, each of them alone
        StringBuilder alone = new StringBuilder();
        for (Shape shape : many) {
            alone.append(' ').append(areas(new Shape[] {shape}, 9));
        }
        System.out.println("and on each of them after:" + alone);
        System.out.println("they are " + names(many));
    }

    static void byOneNameTwice() {
        Pyramid pyramid = new Pyramid();
        StringBuilder both = new StringBuilder();
        for (int round = 0; round < 3; round++) {
            both.append(' ').append(pyramid.both(new Cube(), 2)).append(' ').append(pyramid.both(pyramid, 2));
        }
        System.out.println("the method of the class above, and the method of the object:" + both);
    }

    static String ofThing(Object thing) {
        // called on instances and on arrays of several types by the same three instructions
        boolean itself = thing.equals(thing);
        boolean hashed = thing.getClass().isArray() == (thing.hashCode() == System.identityHashCode(thing));
        String text = thing.toString();
        return thing.getClass().getSimpleName() + (itself && hashed ? " " : " ? ")
                + (text.indexOf('@') > 0 ? text.substring(0, text.indexOf('@')) : text);
    }

    static String ofThings(Object[] things) {
        StringBuilder all = new StringBuilder();
        for (Object thing : things) {
            all.append(all.length() == 0 ? "" : "; ").append(ofThing(thing));
        }
        return all.toString();
    }

    static void onArrays() {
        Object[] things = {new int[2], "text", new long[1], new String[0], 7, new int[3][], new double[1], 'c'};
        String first = ofThings(things);
        System.out.println("on arrays as on instances: " + first
                + (first.equals(ofThings(things)) ? ", and so the second time" : ", but not the second time"));
        int[] ints = {1, 2, 3};
        long[] longs = {4, 5};
        int cloned = 0;
        for (int round = 0; round < 4; round++) {
            cloned += ints.clone().length + longs.clone().length;
        }
        System.out.println("arrays cloned: " + cloned);
    }

    static volatile boolean initializing;
    static volatile boolean initialized;

    static class Slow {
        static int ready;
        static final int EARLY;

        static {
            // Called by the initializer, which sees the class as it is so far: by a name of its
            // own, and by the very one the other threads call by.
            EARLY = during() + answer();
            initializing = true;
            pause(300);
            ready = 42;
            initialized = true;
        }

        static int during() {
            return ready + 1;
        }

        /** Touches nothing of the class: the call alone has a thread wait for the class. */
        static int get() {
            return 42;
        }
    }

    /**
     * What every thread calls, the one that initializes the class among them: nothing, if the
     * call returned before the class was initialized.
     */
    static int answer() {
        int got = Slow.get();
        return initialized ? got : 0;
    }

    static class Broken {
        static int count;

        static {
            if (count == 0) {
                throw new IllegalStateException("never initialized");
            }
        }

        static int value() {
            return count;
        }
    }

    static class Base {
        static int made;

        static int twice(int value) {
            made++;
            return 2 * value;
        }
    }

    static class Derived extends Base {
    }

    static void pause(long millis) {
        try {
            Thread.sleep(millis);
        } catch (InterruptedException e) {
            throw new IllegalStateException(e);
        }
    }

    static void staticCalls() throws InterruptedException {
        int[] got = new int[8];
        Thread[] threads = new Thread[got.length];
        for (int i = 0; i < threads.length; i++) {
            int number = i;
            threads[i] = new Thread(() -> {
                int sum = 0;
                for (int round = 0; round < 50; round++) {
                    sum += answer();
                }
                got[number] = sum;
            });
        }
        // one thread initializes the class, and has called the method by the time the others
        // call it, while the initializer still runs
        threads[0].start();
        while (!initializing) {
            pause(1);
        }
        for (int i = 1; i < threads.length; i++) {
            threads[i].start();
        }
        int all = 0;
        for (int i = 0; i < threads.length; i++) {
            threads[i].join();
            all += got[i] == 50 * 42 ? 1 : 0;
        }
        System.out.println("a static method called while its class is initialized: of 8 threads "
                + all + " waited, and the initializer saw " + Slow.EARLY + ", then " + Slow.during());

        StringBuilder broken = new StringBuilder();
        for (int round = 0; round < 3; round++) {
            try {
                broken.append(Broken.value());
            } catch (Throwable e) {
                broken.append(' ').append(e.getClass().getSimpleName());
            }
        }
        System.out.println("a static method of a class that failed to initialize:" + broken);

        int inherited = 0;
        for (int round = 0; round < 5; round++) {
            inherited += Derived.twice(round) + Base.twice(round);
        }
        System.out.println("a static method called by the name of a class below: " + inherited
                + ", " + Base.made + " times");
    }

    static long mix(int a, long b, double c, Object d, long e, float f) {
        return a + b * 10 + (long) (c * 100) + (d == null ? 0 : d.hashCode() * 1000L) + e * 10000 + (long) (f * 100000);
    }

    static class Counter {
        private long count;

        synchronized long add(long by, double scaled, int times) {
            if (!Thread.holdsLock(this)) {
                throw new IllegalStateException("not locked");
            }
            count += by * times + (long) scaled;
            return count;
        }

        static synchronized boolean locked() {
            return Thread.holdsLock(Counter.class);
        }

        int failing(int value) {
            if (value % 3 == 0) {
                throw new IllegalArgumentException("no " + value);
            }
            return value;
        }
    }

    static void argumentsAndWhatGoesWrong() {
        long mixed = 0;
        for (int round = 0; round < 4; round++) {
            mixed += mix(round, 1L << 33, 1.5, round % 2 == 0 ? null : Integer.valueOf(3), -2, 0.5f);
        }
        Counter counter = new Counter();
        long counted = 0;
        boolean locked = true;
        for (int round = 0; round < 4; round++) {
            counted = counter.add(1L << 32, 2.9, round);
            locked &= Counter.locked() && !Thread.holdsLock(counter) && !Thread.holdsLock(Counter.class);
        }
        System.out.println("arguments of one chunk and of two: " + mixed + " and " + counted
                + ", in a synchronized method: " + locked);

        StringBuilder thrown = new StringBuilder();
        Counter[] counters = {counter, null, counter, counter};
        for (int round = 0; round < 8; round++) {
            try {
                thrown.append(' ').append(counters[round % counters.length].failing(round));
            } catch (NullPointerException e) {
                thrown.append(" null");
            } catch (IllegalArgumentException e) {
                thrown.append(" (").append(e.getMessage()).append(')');
            }
        }
        System.out.println("a call on null and a call that throws, between calls that return:" + thrown);
    }

    static int thrice(int value) {
        return 3 * value;
    }

    static void byHandles() throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle[] handles = {
            lookup.findStatic(CallTargetsExample.class, "thrice", MethodType.methodType(int.class, int.class)),
            lookup.findVirtual(Square.class, "area", MethodType.methodType(int.class, int.class)).bindTo(new Square()),
            lookup.findVirtual(Solid.class, "area", MethodType.methodType(int.class, int.class)).bindTo(new Pyramid()),
        };
        int total = 0;
        for (int round = 0; round < 6; round++) {
            // one instruction, a handle of another kind each time
            total = total * 3 + (int) handles[round % handles.length].invokeExact(round + 1);
        }
        System.out.println("handles of three kinds invoked by one instruction: " + total);
    }

    static void fromSeveralThreads() throws InterruptedException {
        IntUnaryOperator[] operators = {
            x -> x + 1, x -> x + 2, x -> x + 3, x -> x + 4, x -> x + 5, x -> x + 6,
            x -> x + 7, x -> x + 8, x -> x + 9, x -> x + 10, x -> x + 11, x -> x + 12,
        };
        Shape[] shapes = manyShapes();
        long[] sums = new long[8];
        Thread[] threads = new Thread[sums.length];
        for (int i = 0; i < threads.length; i++) {
            int number = i;
            threads[i] = new Thread(() -> {
                long sum = 0;
                // each thread starts with other classes than the rest, and all come to all
                for (int round = 0; round < 3000; round++) {
                    int at = round + number;
                    sum += operators[at % operators.length].applyAsInt(round & 3);
                    sum += shapes[at % shapes.length].area(round & 3);
                    sum += answer() + thrice(round & 1);
                }
                sums[number] = sum;
            });
        }
        for (Thread thread : threads) {
            thread.start();
        }
        StringBuilder all = new StringBuilder();
        for (int i = 0; i < threads.length; i++) {
            threads[i].join();
            all.append(' ').append(sums[i]);
        }
        System.out.println("eight threads calling on objects of many classes at once:" + all);
    }

    public static void main(String[] args) throws Throwable {
        onObjectsOfManyClasses();
        byOneNameTwice();
        onArrays();
        staticCalls();
        argumentsAndWhatGoesWrong();
        byHandles();
        fromSeveralThreads();
    }
}
