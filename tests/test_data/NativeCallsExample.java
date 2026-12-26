package samples.natives.calls;

import java.lang.reflect.Array;
import java.util.Arrays;

/**
 * What a native method is called by, when it is called many times over. One instruction calls a
 * native method of every shape: with no arguments and with five, static and on an object, taking
 * and giving back values of one chunk and of two. A static method of the class above is called
 * by the name of the class below. A method throws and is called again; a method runs Java while
 * it is called; and eight threads call methods at once that none of them has called before.
 */
public class NativeCallsExample {
    static class MyThread extends Thread {
    }

    static class Loaded {
        static int initialized;

        static {
            initialized = 42;
        }
    }

    /** One instruction for each method, run many times. */
    static String everyShape() {
        Object thing = new Object();
        Object other = new Object();
        int[] numbers = {1, 2, 3, 4, 5, 6, 7, 8};
        int[] copies = new int[8];
        Thread current = Thread.currentThread();
        int hash = thing.hashCode();
        long checks = 0;
        for (int i = 0; i < 2000; i++) {
            checks += Thread.currentThread() == current ? 1 : 0;
            checks += thing.hashCode() == hash ? 1 : 0;
            checks += System.identityHashCode(thing) == hash ? 1 : 0;
            checks += thing.getClass() == Object.class ? 1 : 0;
            checks += Float.floatToRawIntBits(-i / 3.0f);
            checks += Double.doubleToRawLongBits(i * -1.5);
            checks += (long) Double.longBitsToDouble(0x4059000000000000L + i);
            checks += CharSequence.class.isInstance("x") ? 1 : 0;
            checks += Number.class.isAssignableFrom(i % 2 == 0 ? Integer.class : String.class) ? 1 : 0;
            checks += int[].class.isArray() && !int.class.isArray() && long.class.isPrimitive() ? 1 : 0;
            checks += numbers.clone().length + Array.getLength(numbers);
            numbers[i % 8] += i;
            System.arraycopy(numbers, i % 4, copies, 1, 4);
            checks += copies[1 + i % 4];
            checks += ("a" + i % 3).intern() == ("a" + i % 3).intern() ? 1 : 0;
            checks += System.nanoTime() > 0 ? 1 : 0;
        }
        return thing.equals(other) + " " + (thing.hashCode() == hash) + " " + Arrays.toString(copies) + " "
                + Double.doubleToRawLongBits(-0.0) + " " + Float.floatToRawIntBits(Float.NaN) + " "
                + Double.longBitsToDouble(0x7ff0000000000000L) + ", checks " + checks;
    }

    /** A static method of the class above, by the name of the class below. */
    static String ofTheClassAbove() {
        int same = 0;
        for (int i = 0; i < 1000; i++) {
            same += MyThread.currentThread() == Thread.currentThread() ? 1 : 0;
            same += MyThread.holdsLock(NativeCallsExample.class) ? 1 : 0;
        }
        synchronized (NativeCallsExample.class) {
            same += MyThread.holdsLock(NativeCallsExample.class) ? 1 : 0;
        }
        return String.valueOf(same);
    }

    interface Call {
        Object make() throws Exception;
    }

    static String outcome(Call call) {
        try {
            return String.valueOf(call.make());
        } catch (Throwable e) {
            return e.getClass().getSimpleName();
        }
    }

    /** A method that throws, and the same one right after, when it does not. */
    static String throwing() {
        Object lock = new Object();
        StringBuilder outcome = new StringBuilder();
        for (int round = 0; round < 3; round++) {
            outcome.append(outcome(() -> Class.forName("no.such.Class" + outcome.length()))).append(' ');
            outcome.append(outcome(() -> Class.forName("java.lang.Object").getSimpleName())).append(' ');
            outcome.append(outcome(() -> {
                lock.notify();
                return "notified";
            })).append(' ');
            outcome.append(outcome(() -> {
                synchronized (lock) {
                    lock.notify();
                }
                return "notified";
            })).append(' ');
            outcome.append(outcome(() -> Array.getLength("no array"))).append(' ');
            outcome.append(outcome(() -> Array.getLength(null))).append(' ');
            outcome.append(outcome(() -> Array.getLength(new long[3]) + Array.getLength(new Object[0][5]))).append(' ');
            outcome.append(outcome(() -> {
                System.arraycopy(null, 0, new int[1], 0, 1);
                return "copied";
            })).append(' ');
            outcome.append(outcome(() -> Array.newInstance(int.class, -1))).append(' ');
            outcome.append(outcome(() -> ((String[]) Array.newInstance(String.class, 2)).length)).append("; ");
        }
        return outcome.toString().trim();
    }

    /** A method that runs Java while it is called: the initializer of a class it loads. */
    static String runningJava() throws Exception {
        Class<?> loaded = Class.forName(Loaded.class.getName());
        Thread started = new Thread(() -> Loaded.initialized++);
        started.start();
        started.join();
        return loaded.getSimpleName() + " " + Loaded.initialized;
    }

    /** Eight threads on methods that none of them has called before. */
    static String atOnce() throws InterruptedException {
        Thread[] threads = new Thread[8];
        int[] sums = new int[8];
        for (int i = 0; i < threads.length; i++) {
            int own = i;
            threads[i] = new Thread(() -> {
                for (int round = 0; round < 2000; round++) {
                    sums[own] += Float.floatToIntBits(round) == Float.floatToRawIntBits(round) ? 1 : 0;
                    sums[own] += Math.abs(StrictMath.sqrt(round * (double) round) - round) < 1e-9 ? 1 : 0;
                    sums[own] += Thread.currentThread() == threads[own] ? 1 : 0;
                    sums[own] += Runtime.getRuntime().availableProcessors() > 0 ? 1 : 0;
                }
            });
        }
        for (Thread thread : threads) {
            thread.start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        return Arrays.toString(sums);
    }

    public static void main(String[] args) throws Exception {
        System.out.println("an instruction calls a native method of every shape: " + everyShape());
        System.out.println("a static method of the class above, by the name of the class below: " + ofTheClassAbove());
        System.out.println("a method that throws, and then does not: " + throwing());
        System.out.println("a method that runs Java: " + runningJava());
        System.out.println("eight threads on methods called for the first time: " + atOnce());
    }
}
