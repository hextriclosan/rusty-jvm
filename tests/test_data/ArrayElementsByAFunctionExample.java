package samples.jit;

/**
 * Elements of arrays, loaded and stored, and the length of an array, for the functions that
 * the code of the just-in-time compiler calls for them: an array of each type of element with
 * its least and largest numbers, a store of a number that is too large for the element, arrays
 * of references and arrays of arrays, and what a program gets for an index that the array does
 * not have and for no array at all. Each method is called twice.
 */
public class ArrayElementsByAFunctionExample {
    public static void main(String[] args) {
        for (int round = 1; round <= 2; round++) {
            System.out.println("round " + round + ": " + ofEachType(round));
            System.out.println("the ends: " + theEnds(round == 1));
            System.out.println("too large for the element: " + narrowed(round * 1000 + 255));
            System.out.println("references: " + references(new String[] {"a", null, "c"}, round));
            System.out.println("an array of arrays: " + grid(4, round));
            System.out.println("a sum in a loop: " + sum(new int[100], round));
            int[] three = {1, 2, 3};
            System.out.println("no such element: " + loadAt(three, -1) + "; " + loadAt(three, 3) + "; "
                    + loadAt(three, 2) + "; " + storeAt(three, -1) + "; " + storeAt(three, 3) + "; "
                    + storeAt(three, 0));
            System.out.println("no array: " + loadAt(null, 0) + "; " + storeAt(null, 0) + "; " + lengthOf(null) + "; "
                    + lengthOf(three));
        }
    }

    static String ofEachType(int round) {
        boolean[] flags = new boolean[2];
        byte[] bytes = new byte[2];
        char[] chars = new char[2];
        short[] shorts = new short[2];
        int[] ints = new int[2];
        float[] floats = new float[2];
        long[] longs = new long[2];
        double[] doubles = new double[2];
        flags[1] = round == 1;
        bytes[1] = (byte) (round - 3);
        chars[1] = (char) ('a' + round);
        shorts[1] = (short) (round * -1000);
        ints[1] = round * 100_000;
        floats[1] = round * 1.5f;
        longs[1] = round * 10_000_000_000L;
        doubles[1] = round / 3.0;
        return flags[1] + " " + bytes[1] + " " + chars[1] + " " + shorts[1] + " " + ints[1] + " " + floats[1] + " "
                + longs[1] + " " + doubles[1] + " " + flags[0] + bytes[0] + (int) chars[0] + shorts[0] + ints[0]
                + floats[0] + longs[0] + doubles[0];
    }

    static String theEnds(boolean least) {
        byte[] bytes = {least ? Byte.MIN_VALUE : Byte.MAX_VALUE};
        char[] chars = {least ? Character.MIN_VALUE : Character.MAX_VALUE};
        short[] shorts = {least ? Short.MIN_VALUE : Short.MAX_VALUE};
        int[] ints = {least ? Integer.MIN_VALUE : Integer.MAX_VALUE};
        float[] floats = {least ? Float.MIN_VALUE : Float.NaN};
        long[] longs = {least ? Long.MIN_VALUE : Long.MAX_VALUE};
        double[] doubles = {least ? -0.0 : Double.NEGATIVE_INFINITY};
        return bytes[0] + " " + (int) chars[0] + " " + shorts[0] + " " + ints[0] + " "
                + Float.floatToIntBits(floats[0]) + " " + longs[0] + " " + Double.doubleToLongBits(doubles[0]);
    }

    // the element takes the lowest bytes of the number
    static String narrowed(int number) {
        byte[] bytes = new byte[1];
        char[] chars = new char[1];
        short[] shorts = new short[1];
        bytes[0] = (byte) number;
        chars[0] = (char) -number;
        shorts[0] = (short) (number * 40);
        return bytes[0] + " " + (int) chars[0] + " " + shorts[0];
    }

    static String references(String[] texts, int round) {
        Object[] objects = new Object[texts.length];
        for (int i = 0; i < texts.length; i++) {
            objects[i] = texts[texts.length - 1 - i];
        }
        texts[1] = "round " + round;
        return objects[0] + " " + objects[1] + " " + objects[2] + " " + texts[1] + " " + objects.length;
    }

    static int grid(int size, int round) {
        int[][] grid = new int[size][size];
        for (int i = 0; i < grid.length; i++) {
            for (int j = 0; j < grid[i].length; j++) {
                grid[i][j] = i * j + round;
            }
        }
        int sum = 0;
        for (int[] row : grid) {
            sum += row[row.length - 1] + row[0];
        }
        return sum;
    }

    static long sum(int[] numbers, int round) {
        for (int i = 0; i < numbers.length; i++) {
            numbers[i] = i * round;
        }
        long sum = 0;
        for (int i = 0; i < numbers.length; i++) {
            sum += numbers[i];
        }
        return sum;
    }

    static String loadAt(int[] numbers, int index) {
        try {
            return "loaded " + numbers[index];
        } catch (RuntimeException e) {
            return e.getClass().getSimpleName() + ": " + e.getMessage();
        }
    }

    static String storeAt(int[] numbers, int index) {
        try {
            numbers[index] = 7;
            return "stored";
        } catch (RuntimeException e) {
            return e.getClass().getSimpleName() + ": " + e.getMessage();
        }
    }

    static String lengthOf(int[] numbers) {
        try {
            return "length " + numbers.length;
        } catch (NullPointerException e) {
            return e.getMessage();
        }
    }
}
