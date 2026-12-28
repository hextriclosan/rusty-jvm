package samples.reflection.callerclass;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.reflect.Method;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * A method of the JDK that asks who called it, {@code MethodHandles.lookup()} here, called many
 * times by callers that take turns. Each call gets the class that made it: by a plain call, by
 * reflection, by a method handle, by reflection on reflection so that the caller is many frames
 * down, and from several threads at once.
 */
public class CallerClassCallsExample {
    static class First {
        static Class<?> asks() {
            return MethodHandles.lookup().lookupClass();
        }

        static Class<?> asksByReflection(Method lookup) throws Exception {
            return ((MethodHandles.Lookup) lookup.invoke(null)).lookupClass();
        }

        static Class<?> asksFromDeep(int depth) {
            return depth == 0 ? asks() : asksFromDeep(depth - 1);
        }
    }

    static class Second {
        static Class<?> asks() {
            return MethodHandles.lookup().lookupClass();
        }

        static Class<?> asksByReflection(Method lookup) throws Exception {
            return ((MethodHandles.Lookup) lookup.invoke(null)).lookupClass();
        }

        /** Calls {@code Method.invoke} by {@code Method.invoke}, {@code levels} times over. */
        static Class<?> asksByReflectionOnReflection(Method lookup, Method invoke, int levels)
                throws Exception {
            Object target = lookup;
            Object[] arguments = {null, new Object[0]};
            for (int level = 1; level < levels; level++) {
                arguments = new Object[] {target, arguments};
                target = invoke;
            }
            Object found = invoke.invoke(target, arguments);
            return ((MethodHandles.Lookup) found).lookupClass();
        }
    }

    interface Third {
        static Class<?> asks() {
            return MethodHandles.lookup().lookupClass();
        }
    }

    static String shortName(Class<?> type) {
        String name = type.getName();
        return name.substring(name.lastIndexOf('$') + 1);
    }

    public static void main(String[] args) throws Throwable {
        callersInTurn();
        byReflection();
        byAHandle();
        fromManyFramesDown();
        fromManyThreads();
    }

    static void callersInTurn() {
        int[] seen = new int[4];
        for (int i = 0; i < 150; i++) {
            Class<?> caller;
            switch (i % 3) {
                case 0: caller = First.asks(); break;
                case 1: caller = Second.asks(); break;
                default: caller = Third.asks(); break;
            }
            seen[caller == First.class ? 0 : caller == Second.class ? 1
                    : caller == Third.class ? 2 : 3]++;
        }
        System.out.println("three callers in turn, a hundred and fifty calls: " + seen[0] + " "
                + seen[1] + " " + seen[2] + ", another " + seen[3]);
        System.out.println("this class asks: "
                + shortName(MethodHandles.lookup().lookupClass()));
    }

    static void byReflection() throws Exception {
        Method lookup = MethodHandles.class.getMethod("lookup");
        int first = 0;
        int second = 0;
        for (int i = 0; i < 80; i++) {
            Class<?> caller = i % 2 == 0 ? First.asksByReflection(lookup)
                    : Second.asksByReflection(lookup);
            first += caller == First.class ? 1 : 0;
            second += caller == Second.class ? 1 : 0;
        }
        System.out.println("the method called by reflection, by two classes in turn: " + first
                + " " + second);

        Method asks = First.class.getDeclaredMethod("asks");
        Method secondAsks = Second.class.getDeclaredMethod("asks");
        System.out.println("a method that asks, called by reflection: "
                + shortName((Class<?>) asks.invoke(null)) + " "
                + shortName((Class<?>) secondAsks.invoke(null)));
    }

    static void byAHandle() throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle asks = lookup.findStatic(First.class, "asks",
                MethodType.methodType(Class.class));
        MethodHandle thirdAsks = lookup.findStatic(Third.class, "asks",
                MethodType.methodType(Class.class));
        int right = 0;
        for (int i = 0; i < 50; i++) {
            right += (Class<?>) asks.invokeExact() == First.class ? 1 : 0;
            right += (Class<?>) thirdAsks.invokeExact() == Third.class ? 1 : 0;
        }
        System.out.println("methods that ask, called by handles a hundred times: " + right);
    }

    static void fromManyFramesDown() throws Exception {
        System.out.println("from forty frames down: " + shortName(First.asksFromDeep(40)));
        Method lookup = MethodHandles.class.getMethod("lookup");
        Method invoke = Method.class.getMethod("invoke", Object.class, Object[].class);
        StringBuilder callers = new StringBuilder();
        for (int levels = 1; levels <= 6; levels++) {
            callers.append(shortName(Second.asksByReflectionOnReflection(lookup, invoke, levels)))
                    .append(' ');
        }
        System.out.println("by reflection on reflection, one to six times over: "
                + callers.toString().trim());
    }

    static void fromManyThreads() throws Exception {
        AtomicInteger right = new AtomicInteger();
        AtomicInteger failed = new AtomicInteger();
        Thread[] threads = new Thread[4];
        for (int number = 0; number < threads.length; number++) {
            boolean even = number % 2 == 0;
            threads[number] = new Thread(() -> {
                try {
                    for (int i = 0; i < 100; i++) {
                        Class<?> caller = even ? First.asks() : Second.asks();
                        if (caller == (even ? First.class : Second.class)) {
                            right.incrementAndGet();
                        }
                    }
                } catch (Throwable e) {
                    failed.incrementAndGet();
                }
            });
            threads[number].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        System.out.println("four threads, two callers: " + right.get() + ", failed "
                + failed.get());
    }
}
