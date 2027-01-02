package samples.javacore.attach;

import java.util.concurrent.CountDownLatch;
import java.util.concurrent.locks.LockSupport;
import java.util.concurrent.locks.ReentrantLock;

/**
 * A program that tools attach to: it has two threads in a deadlock, one that is parked and one that
 * waits for a lock, and ends when its standard input does.
 */
public class AttachTargetExample {
    private static final Object FIRST = new Object();
    private static final Object SECOND = new Object();
    private static final ReentrantLock LOCK = new ReentrantLock();

    public static void main(String[] args) throws Exception {
        CountDownLatch bothHoldOne = new CountDownLatch(2);
        start("one", () -> lockBoth(FIRST, SECOND, bothHoldOne), Thread.State.BLOCKED);
        start("two", () -> lockBoth(SECOND, FIRST, bothHoldOne), null);
        start("parked", LockSupport::park, Thread.State.WAITING);
        LOCK.lock();
        start("locked out", LOCK::lock, Thread.State.WAITING);
        for (Thread thread : Thread.getAllStackTraces().keySet()) {
            while ((thread.getName().equals("one") || thread.getName().equals("two"))
                    && thread.getState() != Thread.State.BLOCKED) {
                Thread.sleep(1);
            }
        }
        System.out.println("ready");
        while (System.in.read() >= 0) {
            // until the input ends
        }
        System.out.println("done");
    }

    private static void start(String name, Runnable task, Thread.State until) throws InterruptedException {
        Thread thread = new Thread(task, name);
        thread.setDaemon(true);
        thread.start();
        while (until == Thread.State.WAITING && thread.getState() != until) {
            Thread.sleep(1);
        }
    }

    private static void lockBoth(Object one, Object other, CountDownLatch bothHoldOne) {
        synchronized (one) {
            bothHoldOne.countDown();
            try {
                bothHoldOne.await();
            } catch (InterruptedException e) {
                throw new AssertionError(e);
            }
            synchronized (other) {
                System.out.println("never");
            }
        }
    }
}
