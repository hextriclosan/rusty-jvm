package samples.javacore.management;

import java.lang.management.ManagementFactory;
import java.lang.management.ThreadMXBean;

/** A thread that was joined has ended for everyone: nothing tells of it as of a live thread. */
public class EndedThreadsExample {
    public static void main(String[] args) throws InterruptedException {
        ThreadMXBean threads = ManagementFactory.getThreadMXBean();
        int before = threads.getThreadCount();
        int withTime = 0;
        int withInfo = 0;
        int listed = 0;
        int counted = 0;
        for (int i = 0; i < Integer.getInteger("rounds", 2_000); i++) {
            Thread thread = new Thread(() -> { });
            thread.start();
            thread.join();
            long id = thread.threadId();
            withTime += threads.getThreadCpuTime(id) == -1 ? 0 : 1;
            withInfo += threads.getThreadInfo(id) == null ? 0 : 1;
            if (i % 20 == 0) {
                for (long live : threads.getAllThreadIds()) {
                    listed += live == id ? 1 : 0;
                }
                counted += threads.getThreadCount() > before ? 1 : 0;
            }
        }
        System.out.println("with a time: " + withTime + ", with an info: " + withInfo);
        System.out.println("listed: " + listed + ", counted: " + counted);
    }
}
