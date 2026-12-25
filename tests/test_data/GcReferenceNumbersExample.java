package samples.gc;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.concurrent.locks.LockSupport;

/**
 * The VM knows an object by a number, and gives the number of an object it collected to one made
 * later. A program is to see nothing of that. It makes and drops objects in rounds, with a
 * collection after each, and what it keeps through them is what it was: by its fields, its hash
 * code, its monitor and the thread it is. What it dropped stays gone. The one thing that does
 * show is the identity hash code, which the VM makes of the number.
 */
public class GcReferenceNumbersExample {
    static final int ROUNDS = 10;
    static final int OBJECTS = 500;

    static class Node {
        final int serial;
        final int[] numbers;
        final String name;
        final Node before;

        Node(int serial, Node before) {
            this.serial = serial;
            this.numbers = new int[serial % 5];
            this.name = Integer.toString(serial);
            this.before = before;
        }

        boolean is(int serial, Node before) {
            return this.serial == serial && this.before == before && numbers.length == serial % 5
                    && name.equals(Integer.toString(serial));
        }
    }

    static final List<Node> kept = new ArrayList<>();
    static final List<Integer> hashCodes = new ArrayList<>();
    static final List<WeakReference<Node>> dropped = new ArrayList<>();

    /** Makes the objects of a round: keeps every seventh, and a weak reference to the one after. */
    static void makeNodes(int round) {
        for (int i = 0; i < OBJECTS; i++) {
            Node last = kept.isEmpty() ? null : kept.get(kept.size() - 1);
            Node node = new Node(round * OBJECTS + i, last);
            if (i % 7 == 0) {
                kept.add(node);
                hashCodes.add(System.identityHashCode(node));
            } else if (i % 7 == 1) {
                dropped.add(new WeakReference<>(node));
            }
        }
    }

    static void keepThroughRounds() {
        boolean gone = true;
        for (int round = 0; round < ROUNDS; round++) {
            makeNodes(round);
            System.gc();
            // what was dropped in any round before stays gone, with its number taken again
            for (WeakReference<Node> reference : dropped) {
                gone &= reference.get() == null;
            }
        }

        boolean whole = true;
        boolean sameHashCodes = true;
        IdentityHashMap<Node, Integer> places = new IdentityHashMap<>();
        int inARound = (OBJECTS + 6) / 7;
        Node before = null;
        for (int place = 0; place < kept.size(); place++) {
            Node node = kept.get(place);
            int serial = place / inARound * OBJECTS + place % inARound * 7;
            whole &= node.is(serial, before);
            sameHashCodes &= System.identityHashCode(node) == hashCodes.get(place);
            places.put(node, place);
            before = node;
        }
        System.out.println("kept through " + ROUNDS + " rounds: " + kept.size() + " objects, each what it was: "
                + whole + ", with the hash code it had: " + sameHashCodes + ", and no two of them one: "
                + (places.size() == kept.size()));
        System.out.println("dropped with a weak reference: " + dropped.size()
                + ", and none of them was found again: " + gone);
    }

    static int entered;

    /** Enters the monitors of new objects, from this thread and another, and waits in one. */
    static boolean lockNewObjects() throws InterruptedException {
        final Object[] locks = new Object[20];
        boolean free = true;
        for (int i = 0; i < locks.length; i++) {
            locks[i] = new Object();
            free &= !Thread.holdsLock(locks[i]);
            synchronized (locks[i]) {
                free &= Thread.holdsLock(locks[i]);
                locks[i].notifyAll();
                entered++;
            }
        }
        Thread other = new Thread() {
            @Override
            public void run() {
                for (Object lock : locks) {
                    synchronized (lock) {
                        entered++;
                    }
                }
            }
        };
        other.start();
        other.join();
        synchronized (locks[0]) {
            locks[0].wait(1);
        }
        return free;
    }

    static void lockThroughRounds() throws InterruptedException {
        boolean free = true;
        for (int round = 0; round < ROUNDS; round++) {
            free &= lockNewObjects();
            System.gc();
        }
        System.out.println("monitors of new objects entered: " + entered + ", each free before: " + free);
    }

    static class Parked extends Thread {
        volatile boolean toGoOn;
        volatile boolean wentOn;

        @Override
        public void run() {
            while (!toGoOn) {
                LockSupport.park(this);
            }
            wentOn = true;
        }
    }

    /** Has new threads park until they are told to go on, each by its own object. */
    static int parkNewThreads() throws InterruptedException {
        Parked[] threads = new Parked[3];
        for (int i = 0; i < threads.length; i++) {
            threads[i] = new Parked();
            threads[i].start();
        }
        int wentOn = 0;
        for (Parked thread : threads) {
            thread.toGoOn = true;
            LockSupport.unpark(thread);
            thread.join();
            wentOn += thread.wentOn ? 1 : 0;
        }
        return wentOn;
    }

    static void parkThroughRounds() throws InterruptedException {
        int wentOn = 0;
        for (int round = 0; round < ROUNDS; round++) {
            wentOn += parkNewThreads();
            System.gc();
        }
        System.out.println("threads that parked and went on when told to: " + wentOn);
    }

    /** Makes objects that are dropped as it returns, and returns their hash codes in order. */
    static int[] hashCodesOfDropped(int count) {
        Object[] objects = new Object[count];
        for (int i = 0; i < count; i++) {
            objects[i] = new Object();
        }
        int[] hashCodes = new int[count];
        for (int i = 0; i < count; i++) {
            hashCodes[i] = System.identityHashCode(objects[i]);
        }
        Arrays.sort(hashCodes);
        return hashCodes;
    }

    static void hashCodesOfNewObjects() {
        int[] ofDropped = hashCodesOfDropped(2_000);
        System.gc();
        Object[] objects = new Object[ofDropped.length];
        for (int i = 0; i < objects.length; i++) {
            objects[i] = new Object();
        }
        int again = 0;
        for (Object object : objects) {
            if (Arrays.binarySearch(ofDropped, System.identityHashCode(object)) >= 0) {
                again++;
            }
        }
        System.out.println("most new objects have the hash code of one that was collected: "
                + (again * 2 > objects.length));
    }

    public static void main(String[] args) throws InterruptedException {
        keepThroughRounds();
        lockThroughRounds();
        parkThroughRounds();
        hashCodesOfNewObjects();
    }
}
