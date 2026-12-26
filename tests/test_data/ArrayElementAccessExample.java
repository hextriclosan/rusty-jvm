package samples.arrays.elements;

import java.util.Arrays;

/**
 * What an instruction loads from an array and stores in one, when it runs many times over, and
 * what {@code System.arraycopy} copies by the lot. One instruction loads and stores an element
 * of every type; what is smaller than an int has its sign, or none; there is no element out of
 * the bounds of an array, and none of no array; an array of objects takes what its type takes;
 * elements are copied to another array and onto their own, and as far as the first that the
 * other does not take; threads write the neighbours of one another; and an array holds its
 * objects through a collection.
 */
public class ArrayElementAccessExample {
    /** One instruction for each type and each way, run many times. */
    static String everyType() {
        boolean[] flags = new boolean[7];
        byte[] bytes = new byte[7];
        char[] chars = new char[7];
        short[] shorts = new short[7];
        int[] ints = new int[7];
        float[] floats = new float[7];
        long[] longs = new long[7];
        double[] doubles = new double[7];
        Object[] objects = new Object[7];
        int[][] rows = new int[7][3];
        long checks = 0;
        for (int i = 0; i < 2000; i++) {
            int at = i % 7;
            flags[at] = (i & 1) == 0;
            bytes[at] = (byte) (i * 7);
            chars[at] = (char) (65535 - i);
            shorts[at] = (short) (i * -17);
            ints[at] = i * 1000003;
            floats[at] = -i / 3.0f;
            longs[at] = Long.MIN_VALUE + i * 4294967311L;
            doubles[at] = Double.MAX_VALUE / (i + 1);
            objects[at] = at == 3 ? null : ints;
            rows[at][i % 3] += i;
            int other = (i + 3) % 7;
            checks += (flags[other] ? 1 : 0) + bytes[other] + chars[other] + shorts[other] + ints[other]
                    + Float.floatToIntBits(floats[other]) + longs[other] + Double.doubleToLongBits(doubles[other])
                    + (objects[other] == ints ? 1 : 0) + rows[other][i % 3];
        }
        return flags[5] + " " + bytes[5] + " " + (int) chars[5] + " " + shorts[5] + " " + ints[5] + " " + floats[5]
                + " " + longs[5] + " " + doubles[5] + " " + (objects[5] == ints) + " " + objects[3] + " "
                + Arrays.toString(rows[5]) + ", checks " + checks;
    }

    /** What is smaller than an int comes back with its sign, and a char with none. */
    static String signs() {
        byte[] bytes = {(byte) 200, (byte) -129, Byte.MIN_VALUE, Byte.MAX_VALUE};
        short[] shorts = {(short) 40000, (short) -32769, Short.MIN_VALUE, Short.MAX_VALUE};
        char[] chars = {(char) -1, (char) 65536, Character.MAX_VALUE, 'a'};
        boolean[] flags = {true, false};
        float[] floats = {-0.0f, Float.NaN, Float.MIN_VALUE, Float.NEGATIVE_INFINITY};
        long sum = 0;
        for (int i = 0; i < 4; i++) {
            sum += bytes[i] + shorts[i] + chars[i];
        }
        return Arrays.toString(bytes) + " " + Arrays.toString(shorts) + " " + (int) chars[0] + " " + (int) chars[1]
                + " " + (int) chars[2] + " " + flags[0] + flags[1] + " " + Arrays.toString(floats) + " " + sum;
    }

    interface Access {
        void at(int index);
    }

    static String outcome(Access access, int index) {
        try {
            access.at(index);
            return "ok";
        } catch (RuntimeException e) {
            return e.getClass().getSimpleName() + (e.getMessage() == null || e instanceof NullPointerException
                    ? "" : " (" + e.getMessage() + ")");
        }
    }

    /** There is no element before the first or past the last, to load or to store. */
    static String bounds() {
        int[] ints = new int[3];
        long[] longs = new long[2];
        Object[] objects = new Object[1];
        byte[] none = new byte[0];
        StringBuilder outcome = new StringBuilder();
        for (int index : new int[] {2, 3, -1, Integer.MIN_VALUE, Integer.MAX_VALUE, 0x20000000}) {
            outcome.append(outcome(at -> ints[at]++, index)).append("; ");
        }
        outcome.append(outcome(at -> longs[at] = 5, 2)).append("; ");
        outcome.append(outcome(at -> longs[at] += longs[at + 1], 1)).append("; ");
        outcome.append(outcome(at -> objects[at] = "x", 1)).append("; ");
        outcome.append(outcome(at -> objects[at].hashCode(), -7)).append("; ");
        outcome.append(outcome(at -> none[at] = 1, 0)).append("; ");
        // and nothing was written by trying
        outcome.append(Arrays.toString(ints)).append(Arrays.toString(longs)).append(Arrays.toString(objects));
        return outcome.toString();
    }

    /** No array has no elements at all. */
    static String ofNoArray() {
        int[] ints = null;
        double[] doubles = null;
        Object[] objects = null;
        return outcome(at -> ints[at] = 1, 0) + " " + outcome(at -> doubles[at] += 1, 0) + " "
                + outcome(at -> objects[at].toString(), 0) + " " + outcome(at -> objects[at] = "x", -1);
    }

    /** An array of objects takes what its own type takes, whatever the variable says. */
    static String whatItTakes() {
        Object[] strings = new String[2];
        Number[] numbers = new Integer[2];
        Object[] rows = new int[2][];
        CharSequence[] texts = new CharSequence[2];
        StringBuilder outcome = new StringBuilder();
        outcome.append(outcome(at -> strings[at] = "x", 0)).append("; ");
        outcome.append(outcome(at -> strings[at] = Integer.valueOf(1), 1)).append("; ");
        outcome.append(outcome(at -> strings[at] = null, 1)).append("; ");
        outcome.append(outcome(at -> numbers[at] = 7, 0)).append("; ");
        outcome.append(outcome(at -> numbers[at] = 7L, 1)).append("; ");
        outcome.append(outcome(at -> rows[at] = new int[3], 0)).append("; ");
        outcome.append(outcome(at -> rows[at] = new long[3], 1)).append("; ");
        outcome.append(outcome(at -> texts[at] = new StringBuilder("y"), 0)).append("; ");
        // the bounds come before the type
        outcome.append(outcome(at -> strings[at] = Integer.valueOf(1), 2)).append("; ");
        outcome.append(strings[0]).append(strings[1]).append(numbers[0]).append(numbers[1])
                .append(((int[]) rows[0]).length).append(rows[1]).append(texts[0]);
        return outcome.toString();
    }

    static String copied(Runnable copy) {
        try {
            copy.run();
            return "ok";
        } catch (RuntimeException e) {
            return e.getClass().getSimpleName() + " (" + e.getMessage() + ")";
        }
    }

    /** Elements copied by the lot, to another array and onto their own. */
    static String byTheLot() {
        int[] ints = {1, 2, 3, 4, 5, 6, 7, 8};
        int[] others = new int[10];
        System.arraycopy(ints, 2, others, 5, 4);
        System.arraycopy(ints, 0, ints, 2, 5);
        long[] longs = {Long.MIN_VALUE, -1, 2, Long.MAX_VALUE, 4};
        System.arraycopy(longs, 1, longs, 0, 4);
        byte[] bytes = {-1, 2, -3, 4, -5};
        System.arraycopy(bytes, 0, bytes, 1, 4);
        char[] chars = "abcdefgh".toCharArray();
        System.arraycopy(chars, 3, chars, 0, 5);
        double[] doubles = {0.5, -1.5, Double.NaN};
        double[] copies = Arrays.copyOf(doubles, 5);
        String[] strings = {"a", "b", null, "d"};
        Object[] objects = new Object[6];
        System.arraycopy(strings, 0, objects, 1, 4);
        System.arraycopy(objects, 1, objects, 2, 4);
        int[][] rows = {{1}, {2, 2}, {3, 3, 3}};
        int[][] cloned = rows.clone();
        cloned[1] = rows[2];
        System.arraycopy(ints, 0, ints, 0, 0);
        return Arrays.toString(others) + Arrays.toString(ints) + Arrays.toString(longs) + Arrays.toString(bytes)
                + new String(chars) + Arrays.toString(copies) + Arrays.toString(objects) + rows[1].length
                + cloned[1].length + (cloned[0] == rows[0]);
    }

    /** What a copy is refused for, and how far it gets when one of the elements is. */
    static String refused() {
        int[] ints = new int[5];
        Object[] objects = {"a", "b", 3, "d"};
        String[] strings = new String[4];
        Object[] allStrings = {"x", "y", null};
        String[] taken = new String[3];
        StringBuilder outcome = new StringBuilder();
        outcome.append(copied(() -> System.arraycopy(allStrings, 0, taken, 0, 3))).append("; ");
        outcome.append(copied(() -> System.arraycopy(objects, 0, strings, 0, 4))).append("; ");
        outcome.append(Arrays.toString(strings)).append(Arrays.toString(taken)).append("; ");
        outcome.append(copied(() -> System.arraycopy(ints, 3, new int[5], 0, 4))).append("; ");
        outcome.append(copied(() -> System.arraycopy(ints, 0, new int[3], 1, 3))).append("; ");
        outcome.append(copied(() -> System.arraycopy(ints, -1, new int[3], 0, 1))).append("; ");
        outcome.append(copied(() -> System.arraycopy(ints, 0, new int[3], 0, -1))).append("; ");
        outcome.append(copied(() -> System.arraycopy(ints, 0, new long[5], 0, 5))).append("; ");
        outcome.append(copied(() -> System.arraycopy(ints, 0, new Object[5], 0, 5))).append("; ");
        outcome.append(copied(() -> System.arraycopy(objects, 0, new int[5], 0, 1))).append("; ");
        outcome.append(copied(() -> System.arraycopy("text", 0, ints, 0, 1))).append("; ");
        try {
            System.arraycopy(null, 0, ints, 0, 1);
            outcome.append("ok");
        } catch (NullPointerException e) {
            outcome.append("NullPointerException");
        }
        return outcome.toString();
    }

    /** Eight threads, each with an element of its own next to those of the others. */
    static String neighbours() throws InterruptedException {
        byte[] bytes = new byte[8];
        short[] shorts = new short[8];
        long[] longs = new long[8];
        Object[] objects = new Object[8];
        Thread[] threads = new Thread[8];
        for (int i = 0; i < threads.length; i++) {
            int own = i;
            threads[i] = new Thread(() -> {
                for (int step = 1; step <= 5000; step++) {
                    bytes[own] = (byte) (bytes[own] + own);
                    shorts[own] = (short) (shorts[own] + own);
                    longs[own] += own * 4294967311L;
                    objects[own] = Integer.valueOf(own * step);
                }
            });
            threads[i].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        return Arrays.toString(bytes) + Arrays.toString(shorts) + Arrays.toString(longs) + Arrays.toString(objects);
    }

    /** An array is all that holds its objects, through collections. */
    static String throughACollection() {
        Object[] held = new Object[50];
        long sum = 0;
        for (int round = 0; round < 20; round++) {
            for (int i = 0; i < held.length; i++) {
                int[] numbers = new int[100];
                numbers[i] = i + round;
                held[i] = i % 5 == 0 ? null : numbers;
            }
            System.gc();
            Object[] copy = new Object[held.length];
            System.arraycopy(held, 0, copy, 0, held.length);
            System.gc();
            for (int i = 0; i < copy.length; i++) {
                sum += copy[i] == null ? 1000 : ((int[]) copy[i])[i];
            }
        }
        return String.valueOf(sum);
    }

    public static void main(String[] args) throws Exception {
        System.out.println("an instruction loads and stores an element of every type: " + everyType());
        System.out.println("what is smaller than an int has its sign: " + signs());
        System.out.println("no element out of the bounds: " + bounds());
        System.out.println("and none of no array: " + ofNoArray());
        System.out.println("an array of objects takes what its type takes: " + whatItTakes());
        System.out.println("copied by the lot: " + byTheLot());
        System.out.println("a copy refused: " + refused());
        System.out.println("eight threads on neighbours: " + neighbours());
        System.out.println("held by an array alone, through collections: " + throughACollection());
    }
}
