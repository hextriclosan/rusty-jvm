package samples.concurrency.parkpermit;

import java.util.concurrent.TimeUnit;
import java.util.concurrent.locks.LockSupport;

/**
 * The permit of {@code LockSupport}: once a thread is unparked, its next {@code park} returns at
 * once, however long after and whatever the thread did in between. It slept, it was unparked
 * while it slept, it ran code no thread had run before at the same time as others. Each probe is
 * a {@code parkNanos} of ten seconds, which returns at once if the permit is there and tells by
 * the time it took if it is not.
 */
public class ParkPermitExample {
    static final long PROBE = TimeUnit.SECONDS.toNanos(10);

    /** Whether a permit is there: parks, and tells whether that returned at once. */
    static boolean permitIsThere() {
        long before = System.nanoTime();
        LockSupport.parkNanos(PROBE);
        return System.nanoTime() - before < PROBE / 2;
    }

    static void throughASleep() throws InterruptedException {
        LockSupport.unpark(Thread.currentThread());
        long before = System.nanoTime();
        Thread.sleep(100);
        boolean slept = System.nanoTime() - before >= TimeUnit.MILLISECONDS.toNanos(100);
        System.out.println("unparked, then asleep for its time: " + slept + ", and the permit is there after: "
                + permitIsThere());
    }

    static void unparkedWhileAsleep() throws InterruptedException {
        final Thread sleeper = Thread.currentThread();
        Thread other = new Thread() {
            @Override
            public void run() {
                try {
                    Thread.sleep(50);
                } catch (InterruptedException e) {
                    throw new IllegalStateException(e);
                }
                LockSupport.unpark(sleeper);
            }
        };
        other.start();
        long before = System.nanoTime();
        Thread.sleep(300);
        boolean slept = System.nanoTime() - before >= TimeUnit.MILLISECONDS.toNanos(300);
        other.join();
        System.out.println("unparked while asleep, it slept its time: " + slept + ", and the permit is there after: "
                + permitIsThere());
    }

    static void onePermit() {
        Thread self = Thread.currentThread();
        LockSupport.unpark(self);
        LockSupport.unpark(self);
        LockSupport.unpark(self);
        boolean first = permitIsThere();
        long before = System.nanoTime();
        LockSupport.parkNanos(TimeUnit.MILLISECONDS.toNanos(200));
        boolean waited = System.nanoTime() - before >= TimeUnit.MILLISECONDS.toNanos(100);
        System.out.println("unparked three times, the permit is there: " + first + ", and once only: " + waited);
    }

    static void unparkedBeforeItParks() throws InterruptedException {
        final boolean[] there = new boolean[1];
        Thread early = new Thread() {
            @Override
            public void run() {
                long sum = 0;
                for (int i = 0; i < 100_000; i++) {
                    sum += i;
                }
                there[0] = sum > 0 && permitIsThere();
            }
        };
        early.start();
        LockSupport.unpark(early);
        early.join();
        System.out.println("unparked as soon as it was started, the permit is there when it parks: " + there[0]);
    }

    static void interrupted() throws InterruptedException {
        final boolean[] results = new boolean[3];
        Thread sleeper = new Thread() {
            @Override
            public void run() {
                try {
                    Thread.sleep(TimeUnit.SECONDS.toMillis(10));
                } catch (InterruptedException e) {
                    results[0] = !Thread.currentThread().isInterrupted();
                }
                // an interrupt grants the permit, as an unpark does: one
                results[1] = permitIsThere();
                long before = System.nanoTime();
                LockSupport.parkNanos(TimeUnit.MILLISECONDS.toNanos(200));
                results[2] = System.nanoTime() - before >= TimeUnit.MILLISECONDS.toNanos(100);
            }
        };
        long before = System.nanoTime();
        sleeper.start();
        Thread.sleep(100);
        sleeper.interrupt();
        sleeper.join();
        boolean early = System.nanoTime() - before < PROBE / 2;
        System.out.println("interrupted in its sleep: " + results[0] + ", well before its time: " + early
                + ", with the permit granted: " + results[1] + ", and once only: " + results[2]);
    }

    /** Methods that no thread has run before the workers do, all at the same time. */
    static class Fresh {
        static int a(int x) { return b(x + 1) + 1; }
        static int b(int x) { return c(x + 2) + 2; }
        static int c(int x) { return d(x + 3) + 3; }
        static int d(int x) { return e(x + 4) + 4; }
        static int e(int x) { return f(x + 5) + 5; }
        static int f(int x) { return g(x + 6) + 6; }
        static int g(int x) { return h(x + 7) + 7; }
        static int h(int x) { return new StringBuilder().append(x).append(':').append(x * 2L).length(); }
    }

    static volatile boolean go;

    static void throughCodeNoThreadRanBefore() throws InterruptedException {
        final int threads = 8;
        final boolean[] there = new boolean[threads];
        final int[] sums = new int[threads];
        Thread[] workers = new Thread[threads];
        for (int i = 0; i < threads; i++) {
            final int index = i;
            workers[i] = new Thread() {
                @Override
                public void run() {
                    while (!go) {
                        Thread.onSpinWait();
                    }
                    sums[index] = Fresh.a(index);
                    there[index] = permitIsThere();
                }
            };
            workers[i].start();
        }
        // each is unparked before any of them runs what none has run before
        for (Thread worker : workers) {
            LockSupport.unpark(worker);
        }
        go = true;
        int stillThere = 0;
        int sum = 0;
        for (int i = 0; i < threads; i++) {
            workers[i].join();
            stillThere += there[i] ? 1 : 0;
            sum += sums[i];
        }
        System.out.println("unparked before they ran code no thread had run before, of " + threads
                + " threads the permit is there for: " + stillThere + " (" + sum + ")");
    }

    public static void main(String[] args) throws InterruptedException {
        throughASleep();
        unparkedWhileAsleep();
        onePermit();
        unparkedBeforeItParks();
        interrupted();
        throughCodeNoThreadRanBefore();
    }
}
