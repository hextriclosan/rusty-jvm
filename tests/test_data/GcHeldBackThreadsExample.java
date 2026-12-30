package samples.gc;

/**
 * A thread that comes back to run Java again and again while another thread collects the heap
 * all the time: from a sleep, and from a wait on a monitor. Each time it comes back the heap is
 * being collected, and it is held back until that is over. The thread that collects lets it go
 * on before it collects again: a VM that did not would start its next collection before the
 * thread has woken up, each time, and the thread would not be done for minutes.
 */
public class GcHeldBackThreadsExample {
    // few: the reference JVM takes from a fifth of a second to some seconds for each
    private static final int ROUNDS = 20;
    private static volatile boolean done;

    public static void main(String[] args) throws InterruptedException {
        Thread collector = new Thread(() -> {
            while (!done) {
                System.gc();
            }
        });
        collector.start();

        int slept = 0;
        for (int round = 0; round < ROUNDS; round++) {
            Thread.sleep(1);
            slept += round;
        }
        System.out.println("naps while another thread collects: " + ROUNDS + " came to " + slept);

        Object monitor = new Object();
        int waited = 0;
        for (int round = 0; round < ROUNDS; round++) {
            synchronized (monitor) {
                monitor.wait(1);
            }
            waited += round;
        }
        System.out.println("waits on a monitor: " + ROUNDS + " came to " + waited);

        done = true;
        collector.join();
        System.out.println("the thread that collected is done");
    }
}
