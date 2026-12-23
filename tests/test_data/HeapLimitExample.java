package samples.gc;

import java.lang.reflect.Array;
import java.util.ArrayList;
import java.util.List;

/**
 * A heap with a limit, 32 megabytes here: what the program drops is collected without its asking,
 * so that it can allocate many times the limit, and what it keeps past the limit ends in an
 * OutOfMemoryError, which it can catch and go on from.
 */
public class HeapLimitExample {
    static final int MB = 1 << 20;
    static final long LIMIT = 32L * MB;

    static class Node {
        final int value;
        final Node next;

        Node(int value, Node next) {
            this.value = value;
            this.next = next;
        }
    }

    /** Half a kilobyte of fields, for objects that are no arrays to fill the heap in good time. */
    static class Wide {
        long a0, a1, a2, a3, a4, a5, a6, a7, b0, b1, b2, b3, b4, b5, b6, b7;
        long c0, c1, c2, c3, c4, c5, c6, c7, d0, d1, d2, d3, d4, d5, d6, d7;
        long e0, e1, e2, e3, e4, e5, e6, e7, f0, f1, f2, f3, f4, f5, f6, f7;
        long g0, g1, g2, g3, g4, g5, g6, g7, h0, h1, h2, h3, h4, h5, h6, h7;
        final Node node;

        Wide(int value) {
            a0 = value;
            h7 = -value;
            node = new Node(value, null);
        }
    }

    static long used() {
        Runtime runtime = Runtime.getRuntime();
        return runtime.totalMemory() - runtime.freeMemory();
    }

    /** Ten times the limit in arrays, of which the last four are kept at any time. */
    static String arraysDropped() {
        byte[][] last = new byte[4][];
        long bytes = 0;
        for (int i = 0; i < 1280; i++) {
            byte[] block = new byte[MB / 4];
            block[0] = (byte) i;
            block[block.length - 1] = (byte) -i;
            last[i % last.length] = block;
            bytes += block.length;
        }
        boolean intact = true;
        for (int i = 1276; i < 1280; i++) {
            byte[] block = last[i % last.length];
            intact &= block[0] == (byte) i && block[block.length - 1] == (byte) -i;
        }
        return bytes + " bytes, the last four of them intact: " + intact;
    }

    /** Three times what the heap starts with in objects, of which the last hundred are kept. */
    static long objectsDropped() {
        Wide[] last = new Wide[100];
        for (int i = 0; i < 48_000; i++) {
            last[i % last.length] = new Wide(i);
        }
        long sum = 0;
        for (Wide wide : last) {
            sum += wide.a0 + wide.h7 + wide.node.value;
        }
        return sum;
    }

    /** Megabyte after megabyte, all of them kept, until there is no room for the next. */
    static String keptUntilFull() {
        List<byte[]> kept = new ArrayList<>();
        try {
            while (true) {
                kept.add(new byte[MB]);
            }
        } catch (OutOfMemoryError e) {
            int megabytes = kept.size();
            kept = null; // what the heap is full of is garbage from here on
            return e.getMessage() + ", with between 28 and 31 megabytes kept: "
                    + (megabytes >= 28 && megabytes <= 31);
        }
    }

    static String messageOf(Runnable allocation) {
        try {
            allocation.run();
            return "allocated";
        } catch (OutOfMemoryError e) {
            return e.getMessage();
        }
    }

    /** What a native method allocates for Java is held to the limit like what `new` allocates. */
    static String natives() {
        int[] source = new int[MB / 4];
        for (int i = 0; i < source.length; i++) {
            source[i] = i;
        }
        int[][] last = new int[3][];
        for (int i = 0; i < 100; i++) {
            last[i % last.length] = source.clone();
        }
        long sum = 0;
        for (int[] copy : last) {
            sum += copy[copy.length - 1] + copy.length;
        }
        for (int i = 0; i < 100; i++) {
            long[] made = (long[]) Array.newInstance(long.class, MB / 8);
            sum += made.length;
        }

        // nothing in these loops allocates but the native methods
        Object[] kept = new Object[64];
        String clones = "all of them made";
        try {
            for (int i = 0; i < kept.length; i++) {
                kept[i] = source.clone();
            }
        } catch (OutOfMemoryError e) {
            clones = e.getMessage();
        }
        java.util.Arrays.fill(kept, null);
        String arrays = "all of them made";
        try {
            for (int i = 0; i < kept.length; i++) {
                kept[i] = Array.newInstance(byte.class, MB);
            }
        } catch (OutOfMemoryError e) {
            arrays = e.getMessage();
        }
        kept = null;
        return sum + ", then clones kept until: " + clones + ", and new arrays until: " + arrays;
    }

    /** The numbers `Runtime` gives of the heap follow what is on it. */
    static String runtimeNumbers() {
        Runtime runtime = Runtime.getRuntime();
        used(); // whatever the first call of these methods leaves behind is garbage by now
        System.gc();
        long start = runtime.totalMemory();
        long before = used();
        byte[] held = new byte[2 * MB];
        long with = used();
        Wide[] wide = new Wide[1000];
        long empty = used();
        for (int i = 0; i < wide.length; i++) {
            wide[i] = new Wide(i);
        }
        long filled = used();

        // twelve megabytes that stay: more than half of what the heap started with
        byte[][] kept = new byte[12][];
        for (int i = 0; i < kept.length; i++) {
            kept[i] = new byte[MB];
        }
        System.gc();
        long grown = runtime.totalMemory();
        long full = used();

        held[0] = 1;
        wide[0] = null;
        kept = null;
        held = null;
        wide = null;
        System.gc();
        long shrunk = runtime.totalMemory();
        long after = used();

        return "max is the limit: " + (runtime.maxMemory() == LIMIT)
                + ", two megabytes take " + (with - before)
                + ", a thousand objects " + (filled - empty)
                + ", total grows with what is kept: " + (grown > start && grown <= LIMIT)
                + ", used follows: " + (full - before >= 14 * MB && after < before + MB)
                + ", total shrinks again: " + (shrunk == start)
                + ", free within total: " + (runtime.freeMemory() <= runtime.totalMemory());
    }

    /** Four threads at once, each allocating twice the limit while it keeps a list of its own. */
    static long[] threads() throws InterruptedException {
        long[] sums = new long[4];
        Thread[] threads = new Thread[sums.length];
        for (int id = 0; id < threads.length; id++) {
            int mine = id;
            threads[id] = new Thread(() -> {
                Node list = null;
                for (int i = 0; i < 1000; i++) {
                    list = new Node(i + mine, list);
                }
                long sum = 0;
                for (int i = 0; i < 1024; i++) {
                    int[] block = new int[MB / 64];
                    block[i] = i + mine;
                    sum += block[i];
                }
                for (Node node = list; node != null; node = node.next) {
                    sum += node.value;
                }
                sums[mine] = sum;
            });
            threads[id].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        return sums;
    }

    /** Megabyte after megabyte again, with nothing to catch what ends it. */
    static void keptWithoutEnd() {
        List<long[]> kept = new ArrayList<>();
        while (true) {
            kept.add(new long[MB / 8]);
        }
    }

    public static void main(String[] args) throws Exception {
        if (args.length > 0) {
            keptWithoutEnd();
        }
        System.out.println("arrays of ten times the limit, dropped: " + arraysDropped());
        System.out.println("objects of three times what the heap starts with, dropped: " + objectsDropped());
        System.out.println("kept until full: " + keptUntilFull());
        System.out.println("an array past the limit: " + messageOf(() -> { long[] a = new long[8 * MB]; }));
        System.out.println("arrays of arrays past the limit: " + messageOf(() -> { byte[][] a = new byte[40][MB]; }));
        System.out.println("and smaller ones after that: " + messageOf(() -> { byte[][] a = new byte[20][MB]; }));
        System.out.println("allocated by native methods: " + natives());
        System.out.println("runtime: " + runtimeNumbers());
        System.out.println("threads at once: " + java.util.Arrays.toString(threads()));
        System.out.println("and still running");
    }
}
