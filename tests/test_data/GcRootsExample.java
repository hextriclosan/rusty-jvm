package samples.gc;

import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.function.Supplier;

/**
 * Whatever a program can still get to has to be there after a collection, however it is held:
 * each section holds objects one way, collects, and reads them back.
 */
public class GcRootsExample {
    static class Node {
        final int value;
        Node next;

        Node(int value, Node next) {
            this.value = value;
            this.next = next;
        }
    }

    enum Color { RED, GREEN, BLUE }

    /** First used after several collections: its initializer runs on a heap that was swept. */
    static class Late {
        static final List<String> NAMES = new ArrayList<>(List.of("late", "but", "here"));
    }

    static Node staticList;
    static final Object[] STATIC_ARRAY = new Object[4];
    static final ThreadLocal<StringBuilder> THREAD_LOCAL = ThreadLocal.withInitial(StringBuilder::new);

    static Node list(int length) {
        Node head = null;
        for (int i = length; i > 0; i--) {
            head = new Node(i, head);
        }
        return head;
    }

    static long sum(Node head) {
        long sum = 0;
        for (Node node = head; node != null; node = node.next) {
            sum += node.value;
        }
        return sum;
    }

    /** Makes garbage: lists nothing holds once this returns, some of them tied into cycles. */
    static void litter(int lists) {
        for (int i = 0; i < lists; i++) {
            Node head = list(50);
            Node tail = head;
            while (tail.next != null) {
                tail = tail.next;
            }
            if (i % 2 == 0) {
                tail.next = head;
            }
        }
    }

    /** Holds a list in a frame of every level, and collects with all of them on the stack. */
    static long deep(int depth) {
        Node mine = list(depth);
        if (depth == 1) {
            System.gc();
            return sum(mine);
        }
        long below = deep(depth - 1);
        return below + sum(mine);
    }

    public static String hello(String name) {
        return "hello, " + name;
    }

    /**
     * Runs threads that all make garbage at the same time and collect in turns. Each holds a list
     * of its own, and reads the one its neighbour published last: once the neighbour has replaced
     * it, nothing but the frame of the thread that reads it holds that list.
     */
    static long[] together(int threads, int rounds) throws InterruptedException {
        Node[] published = new Node[threads];
        for (int i = 0; i < threads; i++) {
            published[i] = list(100);
        }
        CountDownLatch ready = new CountDownLatch(threads);
        CountDownLatch go = new CountDownLatch(1);
        long[] totals = new long[threads];
        Thread[] workers = new Thread[threads];
        for (int i = 0; i < threads; i++) {
            int id = i;
            workers[i] = new Thread(() -> {
                Node mine = list(300 + id);
                ready.countDown();
                try {
                    go.await();
                } catch (InterruptedException e) {
                    throw new IllegalStateException(e);
                }
                long total = 0;
                for (int round = 0; round < rounds; round++) {
                    Node fresh = list(100);
                    Node theirs;
                    synchronized (published) {
                        theirs = published[(id + 1) % threads];
                        published[id] = fresh;
                    }
                    litter(3);
                    if (round % threads == id) {
                        System.gc();
                    }
                    total += sum(theirs) + sum(mine);
                }
                totals[id] = total;
            });
            workers[i].start();
        }
        ready.await();
        go.countDown();
        for (Thread worker : workers) {
            worker.join();
        }
        return totals;
    }

    public static void main(String[] args) throws Exception {
        litter(200);
        System.gc();
        System.out.println("after dropping 200 lists: still running");

        staticList = list(1000);
        STATIC_ARRAY[0] = new int[] {1, 2, 3};
        STATIC_ARRAY[1] = new Object[] {"nested", new long[] {4L, 5L}};
        STATIC_ARRAY[2] = Color.GREEN;
        litter(50);
        System.gc();
        Object[] nested = (Object[]) STATIC_ARRAY[1];
        System.out.println("static fields: " + sum(staticList) + " " + ((int[]) STATIC_ARRAY[0])[2]
                + " " + nested[0] + " " + ((long[]) nested[1])[1] + " " + STATIC_ARRAY[2]);

        System.out.println("frames, thirty deep: " + deep(30));

        Node[][] grid = new Node[3][4];
        for (int i = 0; i < 3; i++) {
            for (int j = 0; j < 4; j++) {
                grid[i][j] = new Node(i * 10 + j, null);
            }
        }
        Node ring = list(5);
        Node last = ring;
        while (last.next != null) {
            last = last.next;
        }
        last.next = ring;
        litter(50);
        System.gc();
        System.out.println("arrays of arrays, and a ring: " + grid[2][3].value + " " + grid[0][0].value
                + " " + ring.next.next.next.next.next.value);

        Map<String, List<Integer>> map = new HashMap<>();
        for (int i = 0; i < 20; i++) {
            map.computeIfAbsent("key" + (i % 5), key -> new ArrayList<>()).add(i);
        }
        String built = new StringBuilder("built ").append(map.size()).toString();
        String interned = (built + "!").intern();
        System.gc();
        System.out.println("collections and strings: " + map.get("key3") + " " + built + " "
                + interned + " " + (interned == "built 5!"));

        Supplier<String> lambda = () -> "captured " + sum(ring.next == null ? null : list(3));
        Method hello = GcRootsExample.class.getMethod("hello", String.class);
        THREAD_LOCAL.get().append("thread local");
        System.gc();
        System.out.println("a lambda, a method, a thread local: " + lambda.get() + ", "
                + hello.invoke(null, "method") + ", " + THREAD_LOCAL.get());

        Object lock = new Object();
        CountDownLatch waiting = new CountDownLatch(1);
        long[] seen = new long[1];
        Thread holder = new Thread(() -> {
            Node held = list(100);
            synchronized (lock) {
                waiting.countDown();
                try {
                    lock.wait();
                } catch (InterruptedException e) {
                    throw new IllegalStateException(e);
                }
            }
            seen[0] = sum(held);
        });
        holder.start();
        waiting.await();
        litter(50);
        System.gc();
        synchronized (lock) {
            lock.notify();
        }
        holder.join();
        System.out.println("a blocked thread's locals: " + seen[0]);

        System.out.println("threads at once: " + Arrays.toString(together(4, 20)));

        try {
            try {
                throw new IllegalStateException("thrown before the collection");
            } finally {
                System.gc();
            }
        } catch (IllegalStateException e) {
            System.out.println("an exception in flight: " + e.getMessage() + ", at "
                    + e.getStackTrace()[0].getMethodName());
        }

        System.gc();
        System.out.println("a class first used now: " + Late.NAMES + " " + Color.valueOf("BLUE").ordinal());
    }
}
