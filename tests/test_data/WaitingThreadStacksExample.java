package samples.concurrency.threads;

import java.util.Arrays;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.locks.LockSupport;

/**
 * The state and the stack of a thread that waits, as another thread sees them, for each way to
 * wait.
 */
public class WaitingThreadStacksExample {
    private static final Object LOCK = new Object();
    private static final Object HELD = new Object();

    private static volatile boolean parked = true;
    private static volatile boolean spinning = true;
    private static volatile int spins;

    interface Waiting {
        void run() throws InterruptedException;
    }

    public static void main(String[] args) throws InterruptedException {
        waiting("park", Thread.State.WAITING, WaitingThreadStacksExample::park);
        waiting("parkNanos", Thread.State.TIMED_WAITING, () -> LockSupport.parkNanos(TimeUnit.MINUTES.toNanos(10)));
        waiting("wait", Thread.State.WAITING, () -> waitFor(0));
        waiting("wait for a time", Thread.State.TIMED_WAITING, () -> waitFor(600_000));
        waiting("sleep", Thread.State.TIMED_WAITING, () -> Thread.sleep(600_000));
        waiting("join", Thread.State.WAITING, endless()::join);
        waiting("deep", Thread.State.WAITING, () -> deep(5));
        monitor();
        unparked();
        notUp();
    }

    private static Thread endless() {
        Thread thread = new Thread(() -> {
            while (true) {
                LockSupport.park();
            }
        }, "endless");
        thread.setDaemon(true);
        thread.start();
        return thread;
    }

    private static void park() {
        LockSupport.park(LOCK);
    }

    private static void waitFor(long millis) throws InterruptedException {
        synchronized (LOCK) {
            LOCK.wait(millis);
        }
    }

    private static void deep(int depth) {
        if (depth == 0) {
            park();
        } else {
            deep(depth - 1);
        }
    }

    private static void enter() {
        synchronized (HELD) {
            System.out.println("entered");
        }
    }

    private static void waiting(String name, Thread.State state, Waiting how) throws InterruptedException {
        Thread thread = new Thread(() -> {
            try {
                how.run();
                System.out.println("over");
            } catch (InterruptedException e) {
                System.out.println("interrupted");
            }
        }, name);
        thread.start();
        show(thread, state);
        thread.interrupt();
        thread.join();
    }

    private static void monitor() throws InterruptedException {
        Thread thread = new Thread(WaitingThreadStacksExample::enter, "enter a monitor");
        synchronized (HELD) {
            thread.start();
            show(thread, Thread.State.BLOCKED);
        }
        thread.join();
    }

    /** A thread that goes on is one that runs. */
    private static void unparked() throws InterruptedException {
        Thread thread = new Thread(() -> {
            while (parked) {
                LockSupport.park();
            }
            while (spinning) {
                spins++;
            }
        }, "unparked");
        thread.start();
        await(thread, Thread.State.WAITING);
        parked = false;
        LockSupport.unpark(thread);
        while (spins == 0) {
            Thread.onSpinWait();
        }
        System.out.println("-- unparked: " + thread.getState() + ", " + thread.getStackTrace().length + " frames");
        spinning = false;
        thread.join();
    }

    private static void notUp() throws InterruptedException {
        Thread thread = new Thread(() -> { }, "not up");
        System.out.println("-- not started: " + thread.getState() + ", " + thread.getStackTrace().length + " frames");
        thread.start();
        thread.join();
        System.out.println("-- ended: " + thread.getState() + ", " + thread.getStackTrace().length + " frames");
    }

    private static void await(Thread thread, Thread.State state) throws InterruptedException {
        while (thread.getState() != state) {
            Thread.sleep(1);
        }
    }

    private static void show(Thread thread, Thread.State state) throws InterruptedException {
        await(thread, state);
        // a thread can wait on its way there too, for a class that another thread loads
        StackTraceElement[] stack = settled(thread);
        System.out.println("-- " + thread.getName() + ": " + thread.getState());
        for (StackTraceElement element : stack) {
            System.out.println("    " + element);
        }
    }

    /** The stack of the thread once it is the same for a while. */
    private static StackTraceElement[] settled(Thread thread) throws InterruptedException {
        StackTraceElement[] stack = thread.getStackTrace();
        int same = 0;
        while (same < 20) {
            Thread.sleep(1);
            StackTraceElement[] now = thread.getStackTrace();
            same = now.length > 0 && Arrays.equals(stack, now) ? same + 1 : 0;
            stack = now;
        }
        return stack;
    }
}
