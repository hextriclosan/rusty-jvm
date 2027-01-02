package samples.concurrency.threads;

import java.util.Map;
import java.util.TreeMap;
import java.util.concurrent.locks.LockSupport;

/** {@code Thread.getAllStackTraces}: the stack of every live thread, the calling one among them. */
public class AllStackTracesExample {
    public static void main(String[] args) throws Exception {
        Thread parked = new Thread(AllStackTracesExample::park, "parked");
        Thread ended = new Thread(() -> { }, "ended");
        parked.setDaemon(true);
        parked.start();
        ended.start();
        ended.join();
        while (parked.getState() != Thread.State.WAITING) {
            Thread.sleep(1);
        }

        Map<String, StackTraceElement[]> stacks = new TreeMap<>();
        Thread.getAllStackTraces().forEach((thread, stack) -> stacks.put(thread.getName(), stack));
        for (String name : new String[] {"main", "parked", "ended"}) {
            System.out.println(name + ":");
            StackTraceElement[] stack = stacks.get(name);
            if (stack == null) {
                System.out.println("  none");
                continue;
            }
            for (StackTraceElement element : stack) {
                // the lines of the JDK differ from release to release
                String of = element.getClassName();
                boolean isOurs = of.startsWith("samples") && !of.contains("Lambda");
                System.out.println("  " + (isOurs ? element : element.getMethodName()));
            }
        }
        System.out.println("of the JDK: " + stacks.containsKey("Reference Handler"));
    }

    private static void park() {
        while (true) {
            LockSupport.park();
        }
    }
}
