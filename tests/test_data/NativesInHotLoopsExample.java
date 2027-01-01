package samples.jit;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;

/** Calls of natives that compiled code answers by itself, and stores of references in arrays. */
public class NativesInHotLoopsExample {
    private static final int ROUNDS = 3_000;

    private static class Plain {}

    private static class Own {
        private final int number;

        private Own(int number) {
            this.number = number;
        }

        @Override
        public int hashCode() {
            return number;
        }

        @Override
        public boolean equals(Object other) {
            return other instanceof Own own && own.number == number;
        }
    }

    private static class ByItsSuper {
        @Override
        public int hashCode() {
            return super.hashCode() ^ 1;
        }
    }

    public static void main(String[] args) throws InterruptedException {
        threads();
        hashes();
        maps();
        stores();
        refusedStores();
    }

    private static void threads() throws InterruptedException {
        List<Thread> threads = new ArrayList<>();
        int[] counts = new int[4];
        for (int i = 0; i < counts.length; i++) {
            int number = i;
            threads.add(new Thread(() -> counts[number] = rounds(Thread.currentThread()), "thread " + i));
        }
        threads.forEach(Thread::start);
        for (Thread thread : threads) {
            thread.join();
        }
        int sum = rounds(Thread.currentThread());
        for (int count : counts) {
            sum += count;
        }
        System.out.println("threads: " + sum + ", not the main one: " + isAnother(threads.get(0)));
    }

    private static int rounds(Thread expected) {
        int count = 0;
        for (int i = 0; i < ROUNDS; i++) {
            if (Thread.currentThread() == expected && own() == expected) {
                count++;
            }
        }
        return count;
    }

    private static Thread own() {
        return Thread.currentThread();
    }

    private static boolean isAnother(Thread thread) {
        boolean another = true;
        for (int i = 0; i < ROUNDS; i++) {
            another &= thread != Thread.currentThread();
        }
        return another;
    }

    private static void hashes() {
        Object[] objects = {new Plain(), new int[3], new Object[1], "text", new Own(-7), new ByItsSuper(),
            Thread.currentThread(), Plain.class, null};
        int[] identities = new int[objects.length];
        int[] hashes = new int[objects.length];
        for (int i = 0; i < objects.length; i++) {
            identities[i] = System.identityHashCode(objects[i]);
            hashes[i] = objects[i] == null ? 0 : objects[i].hashCode();
        }
        int same = 0;
        int above = 0;
        int thrown = 0;
        for (int round = 0; round < ROUNDS; round++) {
            for (int i = 0; i < objects.length; i++) {
                int identity = System.identityHashCode(objects[i]);
                same += identity == identities[i] ? 1 : 0;
                above += identity > 0 ? 1 : 0;
                try {
                    same += hashOf(objects[i]) == hashes[i] ? 1 : 0;
                } catch (NullPointerException e) {
                    thrown++;
                }
            }
        }
        System.out.println("hash codes: " + same + ", above zero: " + above + ", thrown: " + thrown);
        System.out.println("own: " + hashes[3] + ", " + hashes[4] + ", by the super class: "
                + (hashes[5] == (identities[5] ^ 1)) + ", plain: " + (hashes[0] == identities[0]));
    }

    private static int hashOf(Object object) {
        return object.hashCode();
    }

    private static void maps() {
        Map<Object, Integer> hashed = new HashMap<>();
        Map<Object, Integer> identical = new IdentityHashMap<>();
        Object[] keys = new Object[500];
        for (int i = 0; i < keys.length; i++) {
            keys[i] = i % 3 == 0 ? new Own(i) : new Plain();
            hashed.put(keys[i], i);
            identical.put(keys[i], i);
        }
        long sum = 0;
        for (int round = 0; round < 20; round++) {
            for (int i = 0; i < keys.length; i++) {
                sum += hashed.get(keys[i]) - identical.get(keys[i]);
                sum += hashed.containsKey(new Own(i)) ? 1 : 0;
                sum += identical.containsKey(new Own(i)) ? 1_000_000 : 0;
            }
        }
        System.out.println("maps: " + hashed.size() + ", " + identical.size() + ", " + sum);
    }

    private static void stores() {
        Object[] anything = new Object[8];
        Number[] numbers = new Number[8];
        Comparable<?>[] comparable = new Comparable<?>[8];
        int[][] rows = new int[8][];
        Number[] values = {1, 2L, 3.0, 4f, (short) 5, (byte) 6, null};
        long sum = 0;
        for (int i = 0; i < ROUNDS; i++) {
            Number value = values[i % values.length];
            store(anything, i & 7, value);
            store(numbers, i & 7, value);
            store(comparable, i & 7, value == null ? "text" : (Comparable<?>) value);
            store(rows, i & 7, new int[i & 3]);
            sum += anything[i & 7] == numbers[i & 7] ? 1 : 0;
            sum += numbers[i & 7] == null ? 10 : numbers[i & 7].intValue();
            sum += comparable[i & 7] instanceof String ? 100 : 0;
            sum += rows[i & 7].length;
        }
        System.out.println("stores: " + sum);
    }

    private static void store(Object[] array, int index, Object value) {
        array[index] = value;
    }

    private static void refusedStores() {
        Object[][] arrays = {new String[2], new Integer[2], new int[2][], null, new Object[2]};
        Object[] values = {"text", 1, new int[1], new long[1], null};
        int stored = 0;
        int refused = 0;
        int outside = 0;
        int none = 0;
        String message = "";
        for (int i = 0; i < ROUNDS; i++) {
            try {
                store(arrays[i % 5], i % 7 % 3, values[i % 11 % 5]);
                stored++;
            } catch (ArrayStoreException e) {
                // the reference JVM has one exception with no message for a throw that gets hot
                message = refused++ == 0 ? e.getMessage() : message;
            } catch (ArrayIndexOutOfBoundsException e) {
                outside++;
            } catch (NullPointerException e) {
                none++;
            }
        }
        System.out.println("stored: " + stored + ", refused: " + refused + " " + message + ", outside: " + outside
                + ", no array: " + none);
    }
}
