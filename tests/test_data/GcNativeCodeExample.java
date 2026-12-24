package samples.gc;

import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Native code and the collector. A thread that is in native code is not waited for: the heap is
 * collected while it stays there, however long. When native code calls back into the VM, it
 * waits for a collection that is under way, and what it holds by its local references is there
 * afterwards.
 */
public class GcNativeCodeExample {
    static final int MB = 1 << 20;

    static {
        System.loadLibrary("jni_test_lib");
    }

    /** Stays in native code until `unpark` is called. */
    private static native void park();

    private static native boolean isParked();

    private static native void unpark();

    /** An array native code made and held by a local reference alone while it slept. */
    private static native int[] heldThroughANap(int first, int length, int millis);

    /** Calls `between` from native code `rounds` times, with arrays of its own in hand. */
    private static native long callBack(int rounds);

    /** Makes `megabytes` arrays of a megabyte, dropping each for the next; the most ever in use. */
    private static native long makeAndDrop(int megabytes);

    /** What native code asks after each of its arrays. */
    static long usedAfterACollection() {
        System.gc();
        Runtime runtime = Runtime.getRuntime();
        return runtime.totalMemory() - runtime.freeMemory();
    }

    /** What native code has Java do between two of its rounds: make garbage, and collect. */
    static int between(int round) {
        int[] garbage = new int[1024];
        garbage[round % garbage.length] = round;
        if (round % 16 == 0) {
            System.gc();
        }
        return garbage[round % garbage.length];
    }

    /** Collections, asked for and not, while another thread sits in native code. */
    static String whileParked() throws InterruptedException {
        Thread parked = new Thread(GcNativeCodeExample::park);
        parked.start();
        while (!isParked()) {
            Thread.sleep(1);
        }
        for (int i = 0; i < 5; i++) {
            System.gc();
        }
        // twice the heap in arrays that are dropped: it is collected as it fills
        long bytes = 0;
        for (int i = 0; i < 64; i++) {
            bytes += new byte[MB].length;
        }
        boolean still = isParked();
        unpark();
        parked.join();
        return "five times when asked, and as " + bytes / MB + " megabytes were allocated, with it still there " + still;
    }

    /** Native code that keeps calling back, while another thread collects all the time. */
    static String whileCallingBack() throws InterruptedException {
        AtomicBoolean done = new AtomicBoolean();
        Thread collector = new Thread(() -> {
            while (!done.get()) {
                System.gc();
            }
        });
        collector.start();
        long sum = callBack(200);
        int[] held = heldThroughANap(7, 1000, 200);
        done.set(true);
        collector.join();
        long ofHeld = 0;
        for (int value : held) {
            ofHeld += value;
        }
        return "200 rounds came to " + sum + ", and what it held through a nap to " + ofHeld;
    }

    public static void main(String[] args) throws Exception {
        System.out.println("collected with a thread in native code: " + whileParked());
        System.out.println("native code that calls back while another thread collects: " + whileCallingBack());
        System.out.println("64 megabytes that native code made and dropped, with never more than 8 in use: "
                + (makeAndDrop(64) < 8 * MB));
    }
}
