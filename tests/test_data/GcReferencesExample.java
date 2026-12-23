package samples.gc;

import java.lang.ref.Cleaner;
import java.lang.ref.PhantomReference;
import java.lang.ref.Reference;
import java.lang.ref.ReferenceQueue;
import java.lang.ref.SoftReference;
import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import java.util.WeakHashMap;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/**
 * Reference objects: a weak reference does not keep its object, a soft one keeps it while the
 * heap has room, a phantom one tells when it is gone. Each section makes references to objects
 * the program keeps and to objects it drops, collects, and tells what became of them. The heap is
 * limited to 32 megabytes, for the section that fills it.
 */
public class GcReferencesExample {
    /** Long enough for the Reference Handler to get to a reference on the slowest of machines. */
    static final long PATIENCE = 60_000;

    static Reference<?> next(ReferenceQueue<Object> queue) throws InterruptedException {
        return queue.remove(PATIENCE);
    }

    /**
     * Collects, and returns once the Reference Handler is done with all that was cleared: it
     * hands over what one collection cleared before it looks at what the next one did, so a
     * reference made and cleared here comes out of its queue after those.
     */
    static void collectAndSettle() throws InterruptedException {
        for (int round = 0; round < 2; round++) {
            ReferenceQueue<Object> queue = new ReferenceQueue<>();
            WeakReference<Object> last = new WeakReference<>(new Object(), queue);
            System.gc();
            if (next(queue) != last) {
                throw new IllegalStateException("a reference was not put on its queue");
            }
        }
    }

    static String weak() {
        Object kept = new Object();
        WeakReference<Object> toKept = new WeakReference<>(kept);
        WeakReference<Object> toDropped = new WeakReference<>(new Object());
        System.gc();
        return "to what is kept " + (toKept.get() == kept && toKept.refersTo(kept))
                + ", to what was dropped " + toDropped.get() + " " + toDropped.refersTo(null);
    }

    static String queued() throws InterruptedException {
        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        Object kept = new Object();
        WeakReference<Object> toKept = new WeakReference<>(kept, queue);
        WeakReference<Object> toDropped = new WeakReference<>(new Object(), queue);
        // a reference that is dropped itself has nothing to tell anyone
        new WeakReference<>(new Object(), queue);
        System.gc();
        boolean arrived = next(queue) == toDropped;
        collectAndSettle();
        return "the one to what was dropped is on its queue " + arrived
                + ", and no other " + (queue.poll() == null && toKept.get() == kept);
    }

    static String phantom() throws InterruptedException {
        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        Object kept = new Object();
        PhantomReference<Object> toKept = new PhantomReference<>(kept, queue);
        PhantomReference<Object> toDropped = new PhantomReference<>(new Object(), queue);
        System.gc();
        return "never gives its object " + (toKept.get() == null && toKept.refersTo(kept))
                + ", is on its queue once that is gone " + (next(queue) == toDropped)
                + " " + toDropped.refersTo(null);
    }

    /** An object that only the referent of a weak reference refers to goes with that referent. */
    static String chain() {
        Object[] outer = {new Object()};
        WeakReference<Object> toInner = new WeakReference<>(outer[0]);
        WeakReference<Object[]> toOuter = new WeakReference<>(outer);
        outer = null;
        System.gc();
        return (toOuter.get() == null) + " " + (toInner.get() == null);
    }

    static String weakMap() throws InterruptedException {
        Map<Object, String> map = new WeakHashMap<>();
        Object key = new Object();
        map.put(key, "kept");
        for (int i = 0; i < 100; i++) {
            map.put(new Object(), "dropped");
        }
        collectAndSettle();
        return map.size() + " entry left of 101, " + map.get(key);
    }

    static String cleaner() throws InterruptedException {
        Cleaner cleaner = Cleaner.create();
        CountDownLatch dropped = new CountDownLatch(1);
        CountDownLatch kept = new CountDownLatch(1);
        Object object = new Object();
        Cleaner.Cleanable ofKept = cleaner.register(object, kept::countDown);
        cleaner.register(new Object(), dropped::countDown);
        System.gc();
        boolean ran = dropped.await(PATIENCE, TimeUnit.MILLISECONDS);
        long before = kept.getCount();
        ofKept.clean();
        return "cleans up after what was dropped " + ran
                + ", after what is kept only when told to " + before + " " + kept.getCount();
    }

    static String byHand() throws InterruptedException {
        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        Object kept = new Object();
        WeakReference<Object> cleared = new WeakReference<>(kept, queue);
        cleared.clear();
        WeakReference<Object> enqueued = new WeakReference<>(kept, queue);
        boolean first = enqueued.enqueue();
        collectAndSettle();
        return "cleared " + (cleared.get() == null) + ", enqueued " + first + " " + (queue.poll() == enqueued)
                + ", and nothing more of either " + (queue.poll() == null) + " " + enqueued.enqueue();
    }

    static WeakReference<Object> toKept(List<Object> kept, ReferenceQueue<Object> queue) {
        Object object = new Object();
        kept.add(object);
        return new WeakReference<>(object, queue);
    }

    /** `count` references of which every other one is to an object that is dropped. */
    static int[] many(int count) throws InterruptedException {
        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        List<Object> kept = new ArrayList<>();
        List<WeakReference<Object>> references = new ArrayList<>();
        for (int i = 0; i < count; i++) {
            references.add(i % 2 == 0 ? toKept(kept, queue) : new WeakReference<>(new Object(), queue));
        }
        System.gc();
        int onTheQueue = 0;
        while (onTheQueue < count / 2 && next(queue) != null) {
            onTheQueue++;
        }
        int cleared = 0;
        for (WeakReference<Object> reference : references) {
            if (reference.get() == null) {
                cleared++;
            }
        }
        collectAndSettle();
        return new int[] {cleared, onTheQueue, queue.poll() == null ? 0 : 1, kept.size()};
    }

    static String threads() throws InterruptedException {
        int[][] counts = new int[4][];
        Thread[] threads = new Thread[counts.length];
        for (int id = 0; id < threads.length; id++) {
            int mine = id;
            threads[id] = new Thread(() -> {
                try {
                    counts[mine] = many(200 + 20 * mine);
                } catch (InterruptedException e) {
                    throw new IllegalStateException(e);
                }
            });
            threads[id].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        return Arrays.deepToString(counts);
    }

    /** A soft reference keeps its object through a collection, but not through a full heap. */
    static String soft() throws InterruptedException {
        ReferenceQueue<Object> queue = new ReferenceQueue<>();
        Object kept = new Object();
        SoftReference<Object> toKept = new SoftReference<>(kept, queue);
        SoftReference<Object> toDropped = new SoftReference<>(new byte[1 << 20], queue);
        System.gc();
        boolean afterCollection = toDropped.get() != null;

        String error;
        List<byte[]> megabytes = new ArrayList<>();
        try {
            while (true) {
                megabytes.add(new byte[1 << 20]);
            }
        } catch (OutOfMemoryError e) {
            megabytes = null;
            error = e.getMessage();
        }
        return "still there after a collection " + afterCollection
                + ", cleared before " + error + " " + (toDropped.get() == null) + " " + (next(queue) == toDropped)
                + ", but for the one to what is kept " + (toKept.get() == kept);
    }

    public static void main(String[] args) throws Exception {
        System.out.println("a weak reference: " + weak());
        System.out.println("weak references with a queue: " + queued());
        System.out.println("a phantom reference: " + phantom());
        System.out.println("a referent of a referent: " + chain());
        System.out.println("a weak map: " + weakMap());
        System.out.println("a cleaner: " + cleaner());
        System.out.println("by hand: " + byHand());
        System.out.println("two thousand of them, cleared, on the queue, more, kept: " + Arrays.toString(many(2000)));
        System.out.println("threads at once: " + threads());
        System.out.println("soft references: " + soft());
    }
}
