package samples.concurrency.threads;

import java.util.concurrent.CountDownLatch;

/**
 * The main thread is a thread like the others: it is alive, another thread can join it, and it
 * ends when `main` does, before the VM does. With an argument, `main` ends with an exception.
 */
public class MainThreadEndExample {
    private static final CountDownLatch GO_ON = new CountDownLatch(1);

    public static void main(String[] args) throws Exception {
        Thread main = Thread.currentThread();
        System.out.println("alive: " + main.isAlive() + ", " + main.getState() + ", daemon: " + main.isDaemon());
        main.join(1);
        System.out.println("joined itself for a time: " + main.isAlive());

        ThreadLocal<String> local = new ThreadLocal<>();
        local.set("of main");

        Thread joiner = new Thread(() -> {
            try {
                main.join(20);
                System.out.println("joined for a time: " + main.isAlive());
                GO_ON.countDown();
                main.join();
            } catch (InterruptedException e) {
                throw new AssertionError(e);
            }
            System.out.println("main ended: " + main.isAlive() + ", " + main.getState());
            System.out.println("its group: " + main.getThreadGroup());
            System.out.println("its stack: " + main.getStackTrace().length);
            System.out.println("the VM goes on");
        }, "joiner");
        joiner.start();

        Runtime.getRuntime().addShutdownHook(new Thread(() -> {
            System.out.println("hook: " + main.isAlive() + ", " + main.getState() + ", " + joiner.getState());
        }, "hook"));

        GO_ON.await();
        // an interrupt of main is not one of whoever ends the VM
        main.interrupt();
        if (args.length > 0) {
            main.setUncaughtExceptionHandler((thread, e) -> {
                System.out.println(thread.getName() + " is " + thread.getState() + " and ended with " + e);
            });
            if (args[0].equals("throws unhandled")) {
                main.setUncaughtExceptionHandler(null);
            }
            throw new IllegalStateException("the end of main");
        }
        System.out.println("main returns");
    }
}
