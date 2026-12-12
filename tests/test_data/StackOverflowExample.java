package samples.javacore.stackoverflow;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.reflect.Method;

/**
 * Runaway recursion ends in a StackOverflowError rather than in the VM eating memory until
 * something else gives: catchable, with the stack usable again afterwards, and fatal for a thread
 * that lets it escape. It does through method handles and reflection as through plain calls, and
 * a class initializer the stack has no room left for fails with it. A thread that asks for a big
 * stack gets one.
 */
public class StackOverflowExample {
    private static int depth;

    private static final MethodHandle RECURSE_THROUGH_HANDLE;

    static {
        try {
            RECURSE_THROUGH_HANDLE = MethodHandles.lookup().findStatic(
                    StackOverflowExample.class, "recurseThroughHandle", MethodType.methodType(void.class));
        } catch (ReflectiveOperationException e) {
            throw new ExceptionInInitializerError(e);
        }
    }

    static void recurse() {
        depth++;
        recurse();
    }

    static int fibonacci(int n) {
        return n < 2 ? n : fibonacci(n - 1) + fibonacci(n - 2);
    }

    static int deep(int n) {
        return n == 0 ? 0 : 1 + deep(n - 1);
    }

    static void recurseThroughHandle() throws Throwable {
        depth++;
        RECURSE_THROUGH_HANDLE.invokeExact();
    }

    public static void recurseReflectively(Method self) throws ReflectiveOperationException {
        depth++;
        self.invoke(null, self);
    }

    /** With a frame larger than that of the recursion that fills the stack. */
    static class Lazy {
        static final long VALUE;

        static {
            long a0 = 1, a1 = 2, a2 = 3, a3 = 4, a4 = 5, a5 = 6, a6 = 7, a7 = 8, a8 = 9, a9 = 10;
            long b0 = 1, b1 = 2, b2 = 3, b3 = 4, b4 = 5, b5 = 6, b6 = 7, b7 = 8, b8 = 9, b9 = 10;
            VALUE = a0 + a1 + a2 + a3 + a4 + a5 + a6 + a7 + a8 + a9
                    + b0 + b1 + b2 + b3 + b4 + b5 + b6 + b7 + b8 + b9;
        }
    }

    private static Throwable initializationFailure;

    /** Fills the stack, then initializes Lazy in the deepest frame. */
    static void recurseThenInitialize() {
        try {
            recurseThenInitialize();
        } catch (StackOverflowError e) {
            if (initializationFailure == null) {
                try {
                    long value = Lazy.VALUE;
                    initializationFailure = new AssertionError("initialized to " + value);
                } catch (Throwable t) {
                    initializationFailure = t;
                }
            }
        }
    }

    public static void main(String[] args) throws Throwable {
        // Loaded now, so that only its initialization is left for when the stack is full.
        Class<?> lazy = Lazy.class;

        try {
            recurse();
            System.out.println("no overflow");
        } catch (StackOverflowError e) {
            System.out.println("caught " + e.getClass().getName() + ", deeper than 1000: " + (depth > 1000)
                    + ", message: " + e.getMessage());
        }
        System.out.println("fibonacci after the overflow: " + fibonacci(20));

        depth = 0;
        Thread worker = new Thread(StackOverflowExample::recurse);
        worker.setUncaughtExceptionHandler((thread, error) -> System.out.println(
                "worker died of " + error.getClass().getName() + ", deeper than 1000: " + (depth > 1000)));
        worker.start();
        worker.join();

        Thread bigStack = new Thread(null, () -> System.out.println(
                "depth on a thread asking for a 256 MB stack: " + deep(100_000)), "big stack", 256L << 20);
        bigStack.start();
        bigStack.join();

        depth = 0;
        try {
            recurseThroughHandle();
        } catch (StackOverflowError e) {
            System.out.println("method handle recursion: caught " + e.getClass().getName()
                    + ", deeper than 1000: " + (depth > 1000));
        }

        depth = 0;
        Method self = StackOverflowExample.class.getMethod("recurseReflectively", Method.class);
        try {
            recurseReflectively(self);
        } catch (ReflectiveOperationException | StackOverflowError e) {
            Throwable cause = e;
            while (cause.getCause() != null) {
                cause = cause.getCause();
            }
            System.out.println("reflective recursion: ended in " + cause.getClass().getName()
                    + ", deeper than 50: " + (depth > 50));
        }

        recurseThenInitialize();
        System.out.println("initializing " + lazy.getSimpleName() + " with the stack full: " + initializationFailure);
        try {
            System.out.println("initialized later to " + Lazy.VALUE);
        } catch (NoClassDefFoundError e) {
            System.out.println("using it later: " + e.getMessage());
        }

        System.out.println("still running");
    }
}
