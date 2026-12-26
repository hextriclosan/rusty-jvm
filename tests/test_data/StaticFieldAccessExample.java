package samples.fields.staticaccess;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.VarHandle;

/**
 * What an instruction reads and writes of a static field, when it runs many times over. One
 * instruction reads and writes a field of every type; a field is named by the class below the
 * one that declares it; a field of an interface is read; a field is read by the initializer of
 * its class and, meanwhile, by other threads; a class fails to initialize; a method handle and
 * a variable handle set what an instruction reads; threads add to one field at once; and a field
 * holds its object through a collection.
 */
public class StaticFieldAccessExample {
    static boolean flag;
    static byte small;
    static char letter;
    static short medium;
    static int count;
    static float ratio;
    static long total;
    static double precise;
    static Object thing;
    static int[] numbers = {1, 2, 3};
    static volatile long stamp;
    static volatile int steps;

    static final StringBuilder order = new StringBuilder();

    static class Parent {
        static int inherited = 3;

        static {
            order.append("Parent ");
        }
    }

    static class Child extends Parent {
        static int own = 5;

        static {
            order.append("Child ");
        }
    }

    interface Constants {
        // not a constant of the compiler: it is a field that is read
        StringBuilder SHARED = new StringBuilder("shared");
    }

    static volatile boolean initializing;
    static int initializerSaw;

    static class Slow {
        static int value;

        static {
            value = 1;
            // by the instruction the other threads read by
            initializerSaw = readSlow();
            initializing = true;
            pause(300);
            value = 43;
        }
    }

    static int readSlow() {
        return Slow.value;
    }

    static int zero() {
        return 0;
    }

    static class Broken {
        static int value = 1 / zero();
    }

    static void pause(long millis) {
        try {
            Thread.sleep(millis);
        } catch (InterruptedException e) {
            throw new IllegalStateException(e);
        }
    }

    /** One instruction for each field and each way, run many times. */
    static String everyType() {
        long checks = 0;
        for (int i = 0; i < 2000; i++) {
            flag = (i & 1) == 0;
            small = (byte) (i * 7);
            letter = (char) (65535 - i);
            medium = (short) (i * -17);
            count = i * 1000003;
            ratio = -i / 3.0f;
            total = Long.MIN_VALUE + i * 4294967311L;
            precise = Double.MAX_VALUE / (i + 1);
            thing = numbers;
            numbers[i % 3] += i;
            checks += (flag ? 1 : 0) + small + letter + medium + count + Float.floatToIntBits(ratio)
                    + total + Double.doubleToLongBits(precise) + ((int[]) thing)[i % 3];
        }
        return flag + " " + small + " " + (int) letter + " " + medium + " " + count + " " + ratio + " " + total
                + " " + precise + " " + (thing == numbers) + " " + numbers[0] + ", checks " + checks;
    }

    /** The field of the class above, by the name of the class below, which it does not initialize. */
    static String ofTheClassAbove() {
        long sum = 0;
        for (int i = 0; i < 1000; i++) {
            Child.inherited += i;
            sum += Child.inherited;
        }
        String before = order.toString().trim();
        int own = Child.own;
        return sum + " " + Parent.inherited + ", initialized " + before + ", then " + order.toString().trim()
                + " for " + own;
    }

    /** A field of an interface, which is the same object each time it is read. */
    static String ofAnInterface() {
        StringBuilder first = Constants.SHARED;
        int same = 0;
        for (int i = 0; i < 1000; i++) {
            if (Constants.SHARED == first) {
                same++;
            }
        }
        first.append('!');
        return same + " " + Constants.SHARED;
    }

    /** A field read by the initializer of its class, and by seven other threads meanwhile. */
    static String whileInitialized() throws InterruptedException {
        int[] read = new int[8];
        Thread[] threads = new Thread[7];
        for (int i = 0; i < threads.length; i++) {
            int number = i + 1;
            threads[i] = new Thread(() -> {
                while (!initializing) {
                    Thread.onSpinWait();
                }
                read[number] = readSlow();
            });
            threads[i].start();
        }
        read[0] = readSlow();
        int waited = 0;
        for (Thread thread : threads) {
            thread.join();
        }
        for (int value : read) {
            if (value == 43) {
                waited++;
            }
        }
        return "of 8 threads " + waited + " read what it left, and the initializer saw " + initializerSaw
                + ", then " + readSlow();
    }

    /** A field of a class whose initializer throws, read and written again and again. */
    static String ofABrokenClass() {
        StringBuilder outcome = new StringBuilder();
        for (int i = 0; i < 4; i++) {
            try {
                if (i < 3) {
                    outcome.append(Broken.value);
                } else {
                    Broken.value = i;
                    outcome.append("written");
                }
            } catch (Throwable e) {
                outcome.append(e.getClass().getSimpleName());
            }
            outcome.append(' ');
        }
        return outcome.toString().trim();
    }

    /** What is set by other means than an instruction is what the instruction reads, and back. */
    static String byOtherMeans() throws Throwable {
        StringBuilder outcome = new StringBuilder();
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle setter = lookup.findStaticSetter(StaticFieldAccessExample.class, "total", long.class);
        MethodHandle getter = lookup.findStaticGetter(StaticFieldAccessExample.class, "total", long.class);
        setter.invoke(5_000_000_007L);
        outcome.append(total).append(' ');
        total = -6_000_000_011L;
        outcome.append((long) getter.invoke()).append(' ');

        VarHandle handle = lookup.findStaticVarHandle(StaticFieldAccessExample.class, "stamp", long.class);
        stamp = 1L << 40;
        outcome.append(handle.compareAndSet(1L, 2L << 40)).append(' ');
        outcome.append(handle.compareAndSet(1L << 40, 2L << 40)).append(' ');
        outcome.append(stamp).append(' ');
        outcome.append((long) handle.getAndAdd(3L)).append(' ');
        outcome.append(stamp);
        return outcome.toString();
    }

    /** Eight threads add to one field, a step at a time, and none is lost. */
    static String addedByManyThreads() throws Throwable {
        VarHandle handle = MethodHandles.lookup()
                .findStaticVarHandle(StaticFieldAccessExample.class, "steps", int.class);
        Thread[] threads = new Thread[8];
        for (int i = 0; i < threads.length; i++) {
            threads[i] = new Thread(() -> {
                for (int step = 0; step < 2000; step++) {
                    handle.getAndAdd(1);
                }
            });
            threads[i].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        return String.valueOf(steps);
    }

    /** A static field is all that holds an object, through collections. */
    static String throughACollection() {
        long sum = 0;
        for (int round = 0; round < 20; round++) {
            int[] held = new int[1000];
            for (int i = 0; i < held.length; i++) {
                held[i] = i + round;
            }
            thing = held;
            held = null;
            System.gc();
            for (int value : (int[]) thing) {
                sum += value;
            }
        }
        thing = null;
        System.gc();
        return sum + " " + thing;
    }

    public static void main(String[] args) throws Throwable {
        System.out.println("an instruction reads and writes a field of every type: " + everyType());
        System.out.println("the field of the class above, by the name of the class below: " + ofTheClassAbove());
        System.out.println("a field of an interface: " + ofAnInterface());
        System.out.println("a field read while its class is initialized: " + whileInitialized());
        System.out.println("a field of a class that failed to initialize: " + ofABrokenClass());
        System.out.println("set by a method handle and a variable handle: " + byOtherMeans());
        System.out.println("added to by eight threads: " + addedByManyThreads());
        System.out.println("held by a static field alone, through collections: " + throughACollection());
    }
}
