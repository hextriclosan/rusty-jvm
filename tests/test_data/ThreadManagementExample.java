package samples.javacore.management;

import com.sun.management.HotSpotDiagnosticMXBean;
import com.sun.management.VMOption;
import java.lang.management.LockInfo;
import java.lang.management.ManagementFactory;
import java.lang.management.MonitorInfo;
import java.lang.management.ThreadInfo;
import java.lang.management.ThreadMXBean;
import java.util.Arrays;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.locks.ReentrantLock;

/**
 * What a program can ask the VM about its threads: how many there are, what each one does, the
 * locks it holds and the one it waits for, and which threads wait for one another for good.
 */
public class ThreadManagementExample {
    private static final ThreadMXBean THREADS = ManagementFactory.getThreadMXBean();

    private static class Gate {
    }

    private static class Room {
    }

    public static void main(String[] args) throws Exception {
        supported();
        counts();
        states();
        contention();
        times();
        invalid();
        options();
        noDeadlock();
        // the threads of these two never end
        deadlockOfMonitors();
        deadlockOfLocks();
    }

    private static void supported() {
        System.out.println("-- what the VM supports");
        System.out.println(THREADS.isThreadCpuTimeSupported() + ", " + THREADS.isThreadCpuTimeEnabled());
        System.out.println(THREADS.isCurrentThreadCpuTimeSupported());
        System.out.println(THREADS.isThreadContentionMonitoringSupported()
                + ", " + THREADS.isThreadContentionMonitoringEnabled());
        System.out.println(THREADS.isObjectMonitorUsageSupported()
                + ", " + THREADS.isSynchronizerUsageSupported());
    }

    private static void counts() throws InterruptedException {
        System.out.println("-- how many threads there are");
        int before = THREADS.getThreadCount();
        int daemons = THREADS.getDaemonThreadCount();
        long started = THREADS.getTotalStartedThreadCount();
        CountDownLatch end = new CountDownLatch(1);
        Thread[] threads = new Thread[3];
        for (int i = 0; i < threads.length; i++) {
            threads[i] = new Thread(() -> await(end), "counted-" + i);
            threads[i].setDaemon(i == 0);
            threads[i].start();
        }
        System.out.println("more: " + (THREADS.getThreadCount() - before >= 3));
        System.out.println("more daemons: " + (THREADS.getDaemonThreadCount() - daemons >= 1));
        System.out.println("started: " + (THREADS.getTotalStartedThreadCount() - started >= 3));
        System.out.println("peak: " + (THREADS.getPeakThreadCount() >= THREADS.getThreadCount()));
        long[] ids = THREADS.getAllThreadIds();
        System.out.println("among all: " + Arrays.stream(threads)
                .allMatch(thread -> Arrays.stream(ids).anyMatch(id -> id == thread.threadId())));
        end.countDown();
        for (Thread thread : threads) {
            thread.join();
        }
        System.out.println("ended: " + THREADS.getThreadInfo(threads[1].threadId()));
        THREADS.resetPeakThreadCount();
        System.out.println("peak again: " + (THREADS.getPeakThreadCount() >= before));
    }

    private static void await(CountDownLatch latch) {
        try {
            latch.await();
        } catch (InterruptedException e) {
            throw new IllegalStateException(e);
        }
    }

    /** Threads that each stand still in another way. */
    private static void states() throws InterruptedException {
        System.out.println("-- what threads do");
        Gate gate = new Gate();
        Room room = new Room();
        ReentrantLock lock = new ReentrantLock();

        Thread waiting = start("waiting", () -> {
            synchronized (gate) {
                synchronized (room) {
                    waitOn(room);
                }
            }
        });
        untilState(waiting, Thread.State.WAITING);
        Thread blocked = start("blocked", () -> {
            synchronized (gate) {
                System.out.println("blocked goes on");
            }
        });
        untilState(blocked, Thread.State.BLOCKED);
        lock.lock();
        Thread parked = start("parked", () -> {
            lock.lock();
            lock.unlock();
        });
        untilState(parked, Thread.State.WAITING);
        Thread asleep = start("asleep", () -> {
            try {
                Thread.sleep(600_000);
            } catch (InterruptedException e) {
                System.out.println("asleep is interrupted");
            }
        });
        untilState(asleep, Thread.State.TIMED_WAITING);

        for (Thread thread : new Thread[] {waiting, blocked, parked, asleep}) {
            ThreadInfo[] infos = THREADS.getThreadInfo(new long[] {thread.threadId()}, true, true);
            print(infos[0]);
        }
        ThreadInfo own = THREADS.getThreadInfo(new long[] {Thread.currentThread().threadId()}, true, true)[0];
        System.out.println("own: " + own.getThreadState() + ", " + own.getLockedSynchronizers().length
                + " locks: " + own.getLockedSynchronizers()[0].getClassName());

        System.out.println("without a stack: " + THREADS.getThreadInfo(blocked.threadId()).getStackTrace().length);
        System.out.println("two frames: " + THREADS.getThreadInfo(asleep.threadId(), 2).getStackTrace().length);
        ThreadInfo[] all = THREADS.dumpAllThreads(false, false);
        System.out.println("all: " + Arrays.stream(all).anyMatch(info -> info.getThreadName().equals("parked"))
                + ", " + Arrays.stream(all).allMatch(info -> info.getLockedMonitors().length == 0));

        asleep.interrupt();
        asleep.join();
        lock.unlock();
        parked.join();
        synchronized (room) {
            room.notifyAll();
        }
        waiting.join();
        blocked.join();
    }

    private static Thread start(String name, Runnable code) {
        Thread thread = new Thread(code, name);
        thread.setDaemon(true);
        thread.start();
        return thread;
    }

    private static void untilState(Thread thread, Thread.State state) throws InterruptedException {
        while (thread.getState() != state) {
            Thread.sleep(1);
        }
    }

    private static void waitOn(Object object) {
        try {
            object.wait();
        } catch (InterruptedException e) {
            throw new IllegalStateException(e);
        }
    }

    private static void print(ThreadInfo info) {
        System.out.println(info.getThreadName() + ": " + info.getThreadState()
                + ", daemon: " + info.isDaemon() + ", in native code: " + info.isInNative());
        LockInfo lock = info.getLockInfo();
        System.out.println("  waits for " + (lock == null ? null : lock.getClassName())
                + " of " + info.getLockOwnerName());
        for (StackTraceElement element : info.getStackTrace()) {
            // the frames of the JDK differ between its releases
            if (element.getClassName().startsWith("samples.")) {
                System.out.println("  at " + element.getMethodName() + ":" + element.getLineNumber());
            }
        }
        for (MonitorInfo monitor : info.getLockedMonitors()) {
            System.out.println("  holds " + monitor.getClassName()
                    + " since line " + monitor.getLockedStackFrame().getLineNumber());
        }
        for (LockInfo each : info.getLockedSynchronizers()) {
            System.out.println("  owns " + each.getClassName());
        }
    }

    private static void contention() throws InterruptedException {
        System.out.println("-- how often a thread stood still");
        THREADS.setThreadContentionMonitoringEnabled(true);
        Gate gate = new Gate();
        CountDownLatch done = new CountDownLatch(1);
        CountDownLatch end = new CountDownLatch(1);
        Thread thread;
        synchronized (gate) {
            thread = start("stopped", () -> {
                synchronized (gate) {
                    // it had to wait for the monitor
                }
                done.countDown();
                await(end);
            });
            untilState(thread, Thread.State.BLOCKED);
            Thread.sleep(20);
        }
        done.await();
        untilState(thread, Thread.State.WAITING);
        Thread.sleep(20);
        ThreadInfo info = THREADS.getThreadInfo(thread.threadId());
        System.out.println("blocked: " + (info.getBlockedCount() >= 1) + ", " + (info.getBlockedTime() >= 15));
        System.out.println("waited: " + (info.getWaitedCount() >= 1) + ", " + (info.getWaitedTime() >= 15));
        THREADS.setThreadContentionMonitoringEnabled(false);
        info = THREADS.getThreadInfo(thread.threadId());
        System.out.println("not measured: " + info.getBlockedTime() + ", " + info.getWaitedTime());
        end.countDown();
        thread.join();
    }

    private static void times() throws InterruptedException {
        System.out.println("-- the time of the processor");
        long before = THREADS.getCurrentThreadCpuTime();
        long sum = 0;
        // at least one round: on a slow machine the time can be over before the first check
        do {
            sum++;
        } while (THREADS.getCurrentThreadCpuTime() - before < 20_000_000);
        System.out.println("used: " + (sum > 0) + ", " + (THREADS.getCurrentThreadUserTime() > 0));

        CountDownLatch end = new CountDownLatch(1);
        Thread idle = start("idle", () -> await(end));
        untilState(idle, Thread.State.WAITING);
        long own = THREADS.getThreadCpuTime(Thread.currentThread().threadId());
        long ofIdle = THREADS.getThreadCpuTime(idle.threadId());
        System.out.println("of another thread: " + (ofIdle >= 0 && ofIdle < own));
        end.countDown();
        idle.join();
        System.out.println("of one that ended: " + THREADS.getThreadCpuTime(idle.threadId()));

        THREADS.setThreadCpuTimeEnabled(false);
        System.out.println("turned off: " + THREADS.getCurrentThreadCpuTime());
        THREADS.setThreadCpuTimeEnabled(true);
    }

    private static void invalid() {
        System.out.println("-- no such thread");
        System.out.println(Arrays.toString(THREADS.getThreadInfo(new long[] {Long.MAX_VALUE, 987_654_321})));
        try {
            THREADS.getThreadInfo(0);
        } catch (IllegalArgumentException e) {
            System.out.println(e.getMessage());
        }
        try {
            THREADS.getThreadInfo(1, -3);
        } catch (IllegalArgumentException e) {
            System.out.println(e.getMessage());
        }
    }

    private static void options() {
        System.out.println("-- the options of the VM");
        HotSpotDiagnosticMXBean diagnostics =
                ManagementFactory.getPlatformMXBean(HotSpotDiagnosticMXBean.class);
        VMOption most = diagnostics.getVMOption("MaxHeapSize");
        System.out.println(most.getName() + ": "
                + (Long.parseLong(most.getValue()) == Runtime.getRuntime().maxMemory())
                + ", writeable: " + most.isWriteable() + ", " + most.getOrigin());
        try {
            diagnostics.getVMOption("NoSuchOption");
        } catch (IllegalArgumentException e) {
            System.out.println(e.getMessage());
        }
    }

    private static void noDeadlock() {
        System.out.println("-- no deadlock");
        System.out.println(Arrays.toString(THREADS.findDeadlockedThreads()));
        System.out.println(Arrays.toString(THREADS.findMonitorDeadlockedThreads()));
    }

    private static void deadlockOfMonitors() throws InterruptedException {
        System.out.println("-- two monitors");
        Gate gate = new Gate();
        Room room = new Room();
        CountDownLatch both = new CountDownLatch(2);
        Thread first = start("gate-then-room", () -> take(gate, room, both));
        Thread second = start("room-then-gate", () -> take(room, gate, both));
        untilState(first, Thread.State.BLOCKED);
        untilState(second, Thread.State.BLOCKED);
        printDeadlocked(THREADS.findMonitorDeadlockedThreads());
        printDeadlocked(THREADS.findDeadlockedThreads());
    }

    private static void take(Object one, Object other, CountDownLatch both) {
        synchronized (one) {
            both.countDown();
            await(both);
            synchronized (other) {
                System.out.println("never");
            }
        }
    }

    private static void deadlockOfLocks() throws InterruptedException {
        System.out.println("-- two locks");
        ReentrantLock red = new ReentrantLock();
        ReentrantLock blue = new ReentrantLock();
        CountDownLatch both = new CountDownLatch(2);
        Thread first = start("red-then-blue", () -> take(red, blue, both));
        Thread second = start("blue-then-red", () -> take(blue, red, both));
        both.await();
        while (THREADS.findDeadlockedThreads().length < 4) {
            Thread.sleep(1);
        }
        untilState(first, Thread.State.WAITING);
        untilState(second, Thread.State.WAITING);
        System.out.println("of monitors: " + THREADS.findMonitorDeadlockedThreads().length);
        printDeadlocked(THREADS.findDeadlockedThreads());
    }

    private static void take(ReentrantLock one, ReentrantLock other, CountDownLatch both) {
        one.lock();
        both.countDown();
        await(both);
        other.lock();
    }

    private static void printDeadlocked(long[] ids) {
        Arrays.stream(THREADS.getThreadInfo(ids))
                .map(info -> info.getThreadName() + " waits for " + info.getLockOwnerName())
                .sorted()
                .forEach(System.out::println);
    }
}
