package samples.exceptions.stacktrace.frames;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.function.Supplier;

/**
 * The frames of a stack trace: how many of them a throwable keeps, which frames on top of the
 * stack it leaves out, and what each of them tells, when the trace is asked for long after
 * the frames are gone.
 */
public class StackTraceFramesExample {

    static class Base extends Exception {
        Base(String message) {
            super(message);
        }
    }

    static class Derived extends Base {
        Derived(String message) {
            super(message);
        }

        /** Made in a method of the class of the exception, which is no constructor. */
        static Derived made(String message) {
            return new Derived(message);
        }
    }

    /** Fills in its stack trace by itself, as it is allowed to. */
    static class Overriding extends RuntimeException {
        @Override
        public synchronized Throwable fillInStackTrace() {
            return super.fillInStackTrace();
        }
    }

    /** Has no stack trace at all. */
    static class Light extends RuntimeException {
        @Override
        public synchronized Throwable fillInStackTrace() {
            return this;
        }
    }

    /** A class that is no throwable, with a constructor that makes one. */
    static class Holder {
        final Exception held;

        Holder() {
            held = new IllegalStateException("held");
        }
    }

    /** An exception that makes another one, not of its classes, in its constructor. */
    static class Wrapping extends Exception {
        final Exception inner;

        Wrapping() {
            inner = new Base("inner");
        }
    }

    /** No throwable, but a method with the name that fills in a stack trace. */
    static class Helper {
        static Throwable fillInStackTrace(Throwable refilled) {
            return refilled.fillInStackTrace();
        }
    }

    /** The frames of the classes of this file, each as its method and its line. */
    static String own(Throwable thrown) {
        return own(thrown.getStackTrace());
    }

    static String own(StackTraceElement[] elements) {
        StringBuilder frames = new StringBuilder();
        for (StackTraceElement element : elements) {
            String className = element.getClassName();
            if (!className.startsWith("samples.exceptions.stacktrace.frames.")) {
                continue;
            }
            int simple = className.lastIndexOf('$');
            String shortName = simple < 0 ? "Main" : className.substring(simple + 1);
            if (shortName.contains("Lambda")) {
                shortName = "a lambda";
            }
            frames.append(frames.length() == 0 ? "" : " < ").append(shortName).append('.')
                    .append(element.getMethodName()).append(':').append(element.getLineNumber());
        }
        return frames.toString();
    }

    static Throwable atDepth(int depth) {
        if (depth == 0) {
            return new Throwable("deep");
        }
        return atDepth(depth - 1);
    }

    static int sum(int depth) {
        if (depth == 0) {
            Object nothing = null;
            return nothing.hashCode();
        }
        return sum(depth - 1) + 1;
    }

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    public static void main(String[] args) throws Exception {
        // 1. how many frames a throwable keeps: all of them, up to 1,024
        StringBuilder depths = new StringBuilder();
        for (int depth : new int[] {0, 1, 29, 30, 31, 32, 100, 1_020, 1_021, 1_022, 1_023, 1_500}) {
            Throwable thrown = atDepth(depth);
            StackTraceElement[] elements = thrown.getStackTrace();
            depths.append(depth).append(" -> ").append(elements.length).append(depth == 1_500 ? "" : ", ");
        }
        say("frames kept, by the depth of the recursion", depths);
        StackTraceElement[] deep = atDepth(40).getStackTrace();
        say("a trace of 42 frames", deep[0].getMethodName() + ":" + deep[0].getLineNumber() + ", "
                + deep[1].getMethodName() + ":" + deep[1].getLineNumber() + ", ..., "
                + deep[40].getMethodName() + ":" + deep[40].getLineNumber() + ", "
                + deep[41].getMethodName());
        StackTraceElement[] deepest = atDepth(1_500).getStackTrace();
        say("the newest frames of the deepest", deepest[0].getMethodName() + ":" + deepest[0].getLineNumber() + " "
                + deepest[1_023].getMethodName() + ":" + deepest[1_023].getLineNumber());

        // 2. the frames on top that a trace leaves out: those that fill it in, and the constructors
        say("a throwable", own(new Throwable()));
        say("an exception of three classes", own(new Derived("three")));
        say("made by a method of its class", own(Derived.made("made")));
        say("one that fills in by itself", own(new Overriding()));
        say("one with no stack trace", own(new Light()) + "[" + new Light().getStackTrace().length + "]");
        say("made in a constructor of another class", own(new Holder().held));
        Wrapping wrapping = new Wrapping();
        say("made in the constructor of an exception", own(wrapping.inner) + " | " + own(wrapping));
        Supplier<Exception> supplier = () -> new Base("supplied");
        say("made in a lambda", own(supplier.get()));

        // 3. filled in again, at another place
        Exception kept = new Base("kept");
        String first = own(kept);
        kept.fillInStackTrace();
        String again = own(kept);
        Throwable byHelper = Helper.fillInStackTrace(kept);
        say("filled in again", first + " | " + again + " | " + own(byHelper) + " | " + (byHelper == kept));

        // 4. asked for long after the frames are gone, and more than once
        List<Throwable> made = new ArrayList<>();
        for (int depth = 0; depth < 5; depth++) {
            made.add(atDepth(depth));
        }
        StringBuilder later = new StringBuilder();
        for (Throwable thrown : made) {
            later.append(thrown.getStackTrace().length).append(thrown.getStackTrace() == thrown.getStackTrace() ? "?" : "")
                    .append(' ');
        }
        say("asked later", later + own(made.get(2)));

        // 5. an exception that the VM makes: its newest frame is where it happened
        try {
            sum(3);
        } catch (NullPointerException thrown) {
            say("of the VM", own(thrown) + " | " + thrown.getMessage());
        }
        try {
            int[] ints = new int[1];
            ints[atDepth(0).getStackTrace().length] = 1;
        } catch (ArrayIndexOutOfBoundsException thrown) {
            say("of the VM, in main", own(thrown) + " | " + thrown.getMessage());
        }

        // 6. the stack of this thread and of another one
        say("of this thread", own(Thread.currentThread().getStackTrace()));
        CountDownLatch running = new CountDownLatch(1);
        Thread spinning = new Thread(() -> spin(running), "spinning");
        spinning.setDaemon(true);
        spinning.start();
        running.await();
        String ofTheOther = own(spinning.getStackTrace());
        stop = true;
        spinning.join();
        say("of another thread", ofTheOther.replaceAll(":[0-9]+", ""));
    }

    static volatile boolean stop;

    static long spin(CountDownLatch running) {
        running.countDown();
        long turns = 0;
        while (!stop) {
            turns++;
        }
        return turns;
    }
}
