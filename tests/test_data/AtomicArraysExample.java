package samples.concurrency.atomicarrays;

import java.util.concurrent.atomic.AtomicIntegerArray;
import java.util.concurrent.atomic.AtomicLongArray;
import java.util.concurrent.atomic.AtomicReferenceArray;

/**
 * The atomic array classes, each of them built on an array element {@code VarHandle}: every access
 * mode they reach, an index out of bounds, and increments from several threads, none of which may be
 * lost. The long values use both halves of the long, so that a half lost or swapped shows.
 */
public class AtomicArraysExample {
    private static final long BIG = 0x1234_5678_9ABC_DEF0L;

    public static void main(String[] args) throws InterruptedException {
        longs();
        ints();
        references();
        outOfBounds();
        contention();
    }

    private static void longs() {
        AtomicLongArray array = new AtomicLongArray(3);
        array.set(0, BIG);
        System.out.println("long set/get: " + Long.toHexString(array.get(0)));
        array.lazySet(1, -BIG);
        System.out.println("long lazySet: " + array.get(1));
        array.setPlain(2, 7);
        System.out.println("long plain: " + array.getPlain(2));
        array.setOpaque(2, 8);
        System.out.println("long opaque: " + array.getOpaque(2));
        array.setRelease(2, 9);
        System.out.println("long acquire/release: " + array.getAcquire(2));
        System.out.println("long compareAndSet hit: " + array.compareAndSet(0, BIG, BIG + 1));
        System.out.println("long compareAndSet miss: " + array.compareAndSet(0, BIG, 0));
        System.out.println("long compareAndExchange hit: " + Long.toHexString(array.compareAndExchange(0, BIG + 1, BIG + 2)));
        System.out.println("long compareAndExchange miss: " + Long.toHexString(array.compareAndExchange(0, BIG, 0)));
        System.out.println("long compareAndExchangeAcquire: " + Long.toHexString(array.compareAndExchangeAcquire(0, BIG + 2, BIG + 3)));
        System.out.println("long compareAndExchangeRelease: " + Long.toHexString(array.compareAndExchangeRelease(0, BIG + 3, BIG + 4)));
        while (!array.weakCompareAndSetPlain(0, BIG + 4, BIG + 5)) { }
        while (!array.weakCompareAndSetVolatile(0, BIG + 5, BIG + 6)) { }
        while (!array.weakCompareAndSetAcquire(0, BIG + 6, BIG + 7)) { }
        while (!array.weakCompareAndSetRelease(0, BIG + 7, BIG + 8)) { }
        System.out.println("long weakCompareAndSet*: " + Long.toHexString(array.get(0)));
        System.out.println("long getAndSet: " + Long.toHexString(array.getAndSet(0, 100)));
        System.out.println("long getAndAdd: " + array.getAndAdd(0, BIG));
        System.out.println("long addAndGet: " + Long.toHexString(array.addAndGet(0, -BIG)));
        System.out.println("long getAndIncrement: " + array.getAndIncrement(0));
        System.out.println("long incrementAndGet: " + array.incrementAndGet(0));
        System.out.println("long getAndDecrement: " + array.getAndDecrement(0));
        System.out.println("long decrementAndGet: " + array.decrementAndGet(0));
        System.out.println("long getAndUpdate: " + array.getAndUpdate(0, v -> v * 3));
        System.out.println("long updateAndGet: " + array.updateAndGet(0, v -> v << 33));
        System.out.println("long getAndAccumulate: " + array.getAndAccumulate(0, 5, Long::sum));
        System.out.println("long accumulateAndGet: " + array.accumulateAndGet(0, 1L << 40, Math::max));
        System.out.println("long toString: " + array);
    }

    private static void ints() {
        AtomicIntegerArray array = new AtomicIntegerArray(2);
        array.set(0, 5);
        System.out.println("int set/get: " + array.get(0));
        System.out.println("int compareAndSet: " + array.compareAndSet(0, 5, 10));
        System.out.println("int compareAndExchange: " + array.compareAndExchange(0, 10, 11));
        System.out.println("int getAndAdd: " + array.getAndAdd(0, 2));
        System.out.println("int incrementAndGet: " + array.incrementAndGet(0));
        System.out.println("int updateAndGet: " + array.updateAndGet(1, v -> v - 1));
        System.out.println("int toString: " + array);
    }

    private static void references() {
        AtomicReferenceArray<String> array = new AtomicReferenceArray<>(2);
        String first = "first";
        array.set(0, first);
        System.out.println("reference set/get: " + array.get(0));
        // Compared by identity: an equal string that is another object does not match.
        System.out.println("reference compareAndSet other object: " + array.compareAndSet(0, new String(first), "x"));
        System.out.println("reference compareAndSet same object: " + array.compareAndSet(0, first, "second"));
        System.out.println("reference compareAndExchange: " + array.compareAndExchange(0, "second", "third"));
        System.out.println("reference getAndSet: " + array.getAndSet(0, "fourth"));
        System.out.println("reference updateAndGet: " + array.updateAndGet(1, v -> v + "!"));
        System.out.println("reference toString: " + array);
    }

    private static void outOfBounds() {
        AtomicLongArray array = new AtomicLongArray(3);
        attempt("long get", () -> array.get(3));
        attempt("long compareAndSet", () -> array.compareAndSet(-1, 0, 1));
        attempt("long getAndAdd", () -> array.getAndAdd(7, 1));
    }

    private static void attempt(String label, Runnable action) {
        try {
            action.run();
            System.out.println(label + ": no exception");
        } catch (RuntimeException e) {
            System.out.println(label + ": " + e);
        }
    }

    private static void contention() throws InterruptedException {
        final int threads = 4;
        final int increments = 500;
        AtomicLongArray array = new AtomicLongArray(2);
        Thread[] workers = new Thread[threads];
        for (int i = 0; i < threads; i++) {
            workers[i] = new Thread(() -> {
                for (int j = 0; j < increments; j++) {
                    array.incrementAndGet(0);
                    array.addAndGet(1, 1L << 33);
                }
            });
            workers[i].start();
        }
        for (Thread worker : workers) {
            worker.join();
        }
        System.out.println("contended increments: " + array.get(0));
        System.out.println("contended high-half additions: " + (array.get(1) >> 33));
    }
}
