package samples.runtime.runsinsideruns;

import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.IntUnaryOperator;

/**
 * Java code that the VM runs by itself, inside the run of other Java code: a class initializer,
 * a method called by reflection, the method of an access through a var handle. Such runs are
 * inside one another, they end with a value or with an exception, and they go shallow and deep.
 * Each has to find the frames that it runs on as a run of its own would.
 *
 * <p>The first half joins no strings with {@code +} and has no lambda: until a program does one of
 * the two, a call by reflection is a run of its own.
 */
public class RunsInsideRunsExample {
    private static final Object LOCK = new Object();
    private static int held;

    volatile int counter;

    public static void main(String[] args) throws Exception {
        initializers();
        reflection("by the native");
        failures();
        monitors();
        deepAndShallow();

        IntUnaryOperator twice = x -> x * 2;
        say("a lambda, and strings joined: " + twice.applyAsInt(21));
        reflection("by method handles");
        failures();
        varHandles();
        threads();
    }

    // ---- class initializers, each inside the one before ----

    static class Link0 {
        static int depth = Link1.depth + 1;
    }

    static class Link1 {
        static int depth = Link2.depth + 1;
    }

    static class Link2 {
        static int depth = Link3.depth + 1;
    }

    static class Link3 {
        static int depth = Link4.depth + 1;
    }

    static class Link4 {
        static int depth = Link5.depth + 1;
    }

    static class Link5 {
        static int depth = Link6.depth + 1;
    }

    static class Link6 {
        static int depth = Link7.depth + 1;
    }

    static class Link7 {
        static int depth = initializersOnTheStack();
    }

    private static int initializersOnTheStack() {
        int initializers = 0;
        for (StackTraceElement element : new Throwable().getStackTrace()) {
            if (element.getMethodName().equals("<clinit>")) {
                initializers++;
            }
        }
        return initializers;
    }

    private static void initializers() {
        say("initializers on the stack of the last one: ", Link7Count.read());
        say("counted back up: ", Link0.depth);
        // and once more, with nothing left to initialize
        say("counted again: ", Link0.depth + Link3.depth);
    }

    static class Link7Count {
        static int read() {
            // the first use of Link0 runs the eight initializers
            int depth = Link0.depth;
            return Link7.depth;
        }
    }

    // ---- calls by reflection, each inside the one before ----

    public static int down(int levels) throws Exception {
        if (levels == 0) {
            int frames = 0;
            for (StackTraceElement element : new Throwable().getStackTrace()) {
                if (element.getMethodName().equals("down")) {
                    frames++;
                }
            }
            return frames;
        }
        Method down = RunsInsideRunsExample.class.getMethod("down", int.class);
        return (Integer) down.invoke(null, levels - 1) + 1000;
    }

    public static long sum(int from, long to, String text, Object[] objects) {
        return from + to + text.length() + objects.length;
    }

    public static Object[] made(int length) {
        Object[] made = new Object[length];
        for (int i = 0; i < length; i++) {
            made[i] = Integer.valueOf(i * i);
        }
        return made;
    }

    private static void reflection(String how) throws Exception {
        say("by reflection, ", how);
        // 20 runs inside one another, then none, then 3, then 20 again
        say("  down 20: ", down(20));
        say("  down 0: ", down(0));
        say("  down 3: ", down(3));
        say("  down 20: ", down(20));

        Method sum = RunsInsideRunsExample.class.getMethod("sum", int.class, long.class, String.class, Object[].class);
        long total = 0;
        for (int i = 0; i < 300; i++) {
            total += (Long) sum.invoke(null, i, 10_000_000_000L, "four", new Object[i % 5]);
        }
        say("  300 calls: ", total);

        Method made = RunsInsideRunsExample.class.getMethod("made", int.class);
        Object[] squares = (Object[]) made.invoke(null, 6);
        StringBuilder text = new StringBuilder();
        for (Object square : squares) {
            text.append(square).append(' ');
        }
        say("  an array back: ", text.toString().trim());
    }

    // ---- runs that end with an exception ----

    static class Broken {
        static int value = fail("the initializer of Broken");
    }

    static class Sound {
        static int value = 7;
    }

    public static int fail(String what) {
        throw new IllegalStateException(what);
    }

    public static int failThreeDown(int levels) {
        return levels == 0 ? fail("three frames down") : failThreeDown(levels - 1) + 1;
    }

    private static int failures;

    private static void failures() throws Exception {
        failures++;
        Method failThreeDown = RunsInsideRunsExample.class.getMethod("failThreeDown", int.class);
        try {
            failThreeDown.invoke(null, 3);
            say("  no exception");
        } catch (InvocationTargetException e) {
            say("a call that fails: ", e.getCause().getMessage(), ", ", ownFrames(e.getCause()));
        }
        // the next runs are as if that one had not been
        say("  and then down 4: ", down(4));

        try {
            say("  no error: ", Broken.value);
        } catch (ExceptionInInitializerError e) {
            say("an initializer that fails: ", e.getCause().getMessage());
        } catch (NoClassDefFoundError e) {
            say("an initializer that failed before: ", e.getMessage());
        }
        say("  and then another class: ", Sound.value + failures);
    }

    // The frames of this class in the stack trace of `thrown`, newest first.
    private static String ownFrames(Throwable thrown) {
        StringBuilder frames = new StringBuilder();
        for (StackTraceElement element : thrown.getStackTrace()) {
            if (element.getClassName().startsWith("samples.runtime.runsinsideruns.")) {
                frames.append(element.getMethodName()).append(' ');
            }
        }
        return frames.toString().trim();
    }

    // ---- a run that holds a monitor when it fails ----

    public static synchronized int failWithTheMonitorOfTheClass() {
        synchronized (LOCK) {
            held++;
            throw new IllegalStateException("with two monitors");
        }
    }

    public static synchronized int takeTheMonitorOfTheClass() {
        synchronized (LOCK) {
            return ++held;
        }
    }

    private static void monitors() throws Exception {
        Method failing = RunsInsideRunsExample.class.getMethod("failWithTheMonitorOfTheClass");
        for (int i = 0; i < 3; i++) {
            try {
                failing.invoke(null);
            } catch (InvocationTargetException e) {
                // it gave up both monitors
            }
        }
        int[] taken = new int[1];
        Thread other = new Thread(new Runnable() {
            @Override
            public void run() {
                taken[0] = takeTheMonitorOfTheClass();
            }
        });
        other.start();
        other.join();
        say("another thread took the monitors after three runs that failed with them: ", taken[0]);
    }

    // ---- a run that goes deep, among runs that do not ----

    public static int deep(int levels) {
        return levels == 0 ? 0 : deep(levels - 1) + 1;
    }

    private static void deepAndShallow() throws Exception {
        Method deep = RunsInsideRunsExample.class.getMethod("deep", int.class);
        StringBuilder depths = new StringBuilder();
        for (int levels : new int[]{2, 500, 3, 40, 70, 1, 500, 2}) {
            depths.append(deep.invoke(null, levels)).append(' ');
        }
        say("deep and shallow: ", depths.toString().trim());
    }

    // ---- accesses through var handles ----

    private static void varHandles() throws Exception {
        AtomicReference<String> reference = new AtomicReference<>("start");
        AtomicBoolean flag = new AtomicBoolean();
        VarHandle counter = MethodHandles.lookup().findVarHandle(RunsInsideRunsExample.class, "counter", int.class);
        RunsInsideRunsExample example = new RunsInsideRunsExample();
        int swapped = 0;
        for (int i = 0; i < 500; i++) {
            String next = "value " + i;
            if (reference.compareAndSet(reference.get(), next)) {
                swapped++;
            }
            if (flag.compareAndSet(i % 2 == 1, i % 2 == 0)) {
                swapped++;
            }
            counter.getAndAdd(example, 3);
        }
        say("var handles: " + swapped + " swaps, " + reference.get() + ", " + flag.get() + ", " + (int) counter.getVolatile(example));
        try {
            counter.set(example, "no number");
            say("  no exception");
        } catch (RuntimeException e) {
            say("  a value of the wrong type: " + e.getClass().getSimpleName());
        }
        say("  and then: " + (int) counter.getAndAdd(example, 1));
    }

    // ---- threads, each with runs of its own ----

    private static void threads() throws Exception {
        long[] results = new long[4];
        Thread[] threads = new Thread[4];
        for (int t = 0; t < threads.length; t++) {
            int number = t;
            threads[t] = new Thread(() -> {
                try {
                    AtomicReference<Integer> reference = new AtomicReference<>(0);
                    long result = 0;
                    for (int i = 0; i < 100; i++) {
                        result += down(number + i % 3);
                        reference.set(reference.get() + 1);
                    }
                    results[number] = result + reference.get();
                } catch (Exception e) {
                    results[number] = -1;
                }
            });
            threads[t].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        say("four threads: " + results[0] + " " + results[1] + " " + results[2] + " " + results[3]);
    }

    private static void say(Object... parts) {
        StringBuilder line = new StringBuilder();
        for (Object part : parts) {
            line.append(part);
        }
        System.out.println(line);
    }
}
