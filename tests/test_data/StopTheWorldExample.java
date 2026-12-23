package samples.concurrency.threads;

import java.io.IOException;
import java.util.Arrays;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.locks.LockSupport;

public class StopTheWorldExample {
    static final CountDownLatch slowStarted = new CountDownLatch(1);
    static final CountDownLatch slowMayFinish = new CountDownLatch(1);
    static volatile boolean enough;

    /** A class whose initializer blocks for as long as the test wants. */
    static class Slow {
        static final int VALUE;

        static {
            slowStarted.countDown();
            try {
                slowMayFinish.await();
            } catch (InterruptedException e) {
                throw new IllegalStateException(e);
            }
            VALUE = Integer.parseInt("42");
        }
    }

    public static void main(String[] args) throws Exception {
        whileThreadsRun();
        whileThreadsAreBlocked();
    }

    /** The world stops again and again under threads that keep running, and their work is whole. */
    private static void whileThreadsRun() throws InterruptedException {
        int count = 4;
        boolean[] whole = new boolean[count];
        CountDownLatch running = new CountDownLatch(count);
        Thread[] workers = new Thread[count];
        for (int k = 0; k < count; k++) {
            int index = k;
            workers[k] = new Thread(() -> {
                running.countDown();
                long sum = 0;
                long n = 0;
                while (!enough) {
                    int[] fresh = {(int) (n % 7)};
                    sum += fresh[0];
                    n++;
                }
                long rest = n % 7;
                whole[index] = sum == 21 * (n / 7) + rest * (rest - 1) / 2;
            });
        }
        for (Thread worker : workers) {
            worker.start();
        }
        running.await();
        int stops = 0;
        while (stops < 50) {
            System.gc();
            stops++;
        }
        enough = true;
        for (Thread worker : workers) {
            worker.join();
        }
        System.out.println("stopped the world " + stops + " times while " + count + " threads ran,"
                + " and their sums are whole: " + Arrays.toString(whole));
    }

    /** A thread that is blocked never gets to a safepoint, and must not keep the world from stopping. */
    private static void whileThreadsAreBlocked() throws Exception {
        CountDownLatch aboutToBlock = new CountDownLatch(6);
        String[] outcomes = new String[6];

        Thread reader = new Thread(() -> {
            aboutToBlock.countDown();
            try {
                System.in.read();
            } catch (IOException e) {
                throw new IllegalStateException(e);
            }
        });
        // nothing is ever written to the standard input, so this one stays blocked
        reader.setDaemon(true);

        Thread sleeper = new Thread(() -> {
            aboutToBlock.countDown();
            try {
                Thread.sleep(3_600_000);
                outcomes[0] = "slept";
            } catch (InterruptedException e) {
                outcomes[0] = "interrupted";
            }
        });

        Object condition = new Object();
        Thread waiter = new Thread(() -> {
            synchronized (condition) {
                aboutToBlock.countDown();
                try {
                    condition.wait();
                    outcomes[1] = "notified";
                } catch (InterruptedException e) {
                    outcomes[1] = "interrupted";
                }
            }
        });

        boolean[] unparked = new boolean[1];
        Thread parker = new Thread(() -> {
            aboutToBlock.countDown();
            while (!unparked[0]) {
                LockSupport.park();
            }
            outcomes[2] = "unparked";
        });

        Object monitor = new Object();
        Thread contender = new Thread(() -> {
            aboutToBlock.countDown();
            synchronized (monitor) {
                outcomes[3] = "entered";
            }
        });

        Thread initializer = new Thread(() -> outcomes[4] = "initialized " + Slow.VALUE);
        Thread user = new Thread(() -> {
            aboutToBlock.countDown();
            outcomes[5] = "used " + Slow.VALUE;
        });

        long millis;
        synchronized (monitor) {
            initializer.start();
            slowStarted.await();
            for (Thread thread : new Thread[] {reader, sleeper, waiter, parker, contender, user}) {
                thread.start();
            }
            aboutToBlock.await();
            while (contender.getState() != Thread.State.BLOCKED
                    || sleeper.getState() != Thread.State.TIMED_WAITING
                    || waiter.getState() != Thread.State.WAITING) {
                Thread.sleep(10);
            }
            // the others have no state to tell that they are blocked by
            Thread.sleep(300);

            long start = System.nanoTime();
            for (int i = 0; i < 5; i++) {
                System.gc();
            }
            millis = (System.nanoTime() - start) / 1_000_000;
        }
        System.out.println("stopped the world five times with threads blocked in read, sleep, wait"
                + " and park, on a monitor and on a class being initialized: " + (millis < 30_000));

        sleeper.interrupt();
        synchronized (condition) {
            condition.notify();
        }
        unparked[0] = true;
        LockSupport.unpark(parker);
        slowMayFinish.countDown();
        for (Thread thread : new Thread[] {sleeper, waiter, parker, contender, initializer, user}) {
            thread.join();
        }
        System.out.println("and they went on afterwards: " + Arrays.toString(outcomes));
    }
}
