package samples.arrays.copy.bytypes;

import java.util.Arrays;

/**
 * Copies of arrays with {@code System.arraycopy} and {@code clone}: arrays of each primitive
 * type, an array onto itself in both directions, arrays of references of one type and of two
 * types, arrays of arrays, and the copies that the types of the arrays refuse.
 */
public class ArrayCopyByTypesExample {
    interface Shape {
    }

    static class Circle implements Shape {
        @Override
        public String toString() {
            return "circle";
        }
    }

    static class Square implements Shape {
        @Override
        public String toString() {
            return "square";
        }
    }

    public static void main(String[] args) {
        primitives();
        ontoItself();
        references();
        arraysOfArrays();
        refused();
        clones();
        manyBytes();
    }

    // An array of each primitive type, whose elements take one, two, four and eight bytes.
    private static void primitives() {
        boolean[] booleans = {true, false, true, true, false};
        boolean[] booleansCopy = new boolean[7];
        System.arraycopy(booleans, 1, booleansCopy, 2, 4);
        System.out.println("boolean: " + Arrays.toString(booleansCopy));

        byte[] bytes = {Byte.MIN_VALUE, -1, 0, 1, Byte.MAX_VALUE};
        byte[] bytesCopy = new byte[7];
        System.arraycopy(bytes, 0, bytesCopy, 1, 5);
        System.out.println("byte: " + Arrays.toString(bytesCopy));

        short[] shorts = {Short.MIN_VALUE, -1, 0, 1, Short.MAX_VALUE};
        short[] shortsCopy = new short[7];
        System.arraycopy(shorts, 2, shortsCopy, 0, 3);
        System.out.println("short: " + Arrays.toString(shortsCopy));

        char[] chars = {'a', 'é', '中', '￿', 'z'};
        char[] charsCopy = new char[6];
        System.arraycopy(chars, 0, charsCopy, 1, 5);
        System.out.println("char: " + Arrays.toString(codes(charsCopy)));

        int[] ints = {Integer.MIN_VALUE, -1, 0, 1, Integer.MAX_VALUE};
        int[] intsCopy = new int[5];
        System.arraycopy(ints, 0, intsCopy, 0, 5);
        System.out.println("int: " + Arrays.toString(intsCopy));

        float[] floats = {Float.NEGATIVE_INFINITY, -0.0f, Float.MIN_VALUE, 1.5f, Float.NaN};
        float[] floatsCopy = new float[6];
        System.arraycopy(floats, 1, floatsCopy, 2, 4);
        System.out.println("float: " + Arrays.toString(floatsCopy));

        long[] longs = {Long.MIN_VALUE, -1L, 0L, 0x0102030405060708L, Long.MAX_VALUE};
        long[] longsCopy = new long[6];
        System.arraycopy(longs, 0, longsCopy, 1, 5);
        System.out.println("long: " + Arrays.toString(longsCopy));

        double[] doubles = {Double.NEGATIVE_INFINITY, -0.0, Double.MIN_VALUE, Math.PI, Double.NaN};
        double[] doublesCopy = new double[5];
        System.arraycopy(doubles, 3, doublesCopy, 0, 2);
        System.out.println("double: " + Arrays.toString(doublesCopy));

        // no element at all: at the end of both arrays as well
        System.arraycopy(ints, 5, intsCopy, 5, 0);
        System.arraycopy(ints, 2, intsCopy, 0, 0);
        System.out.println("no element: " + Arrays.toString(intsCopy));
    }

    // The elements of one array, moved up and down by one and by more than they are: what is
    // read is what was there before the copy.
    private static void ontoItself() {
        byte[] bytes = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10};
        System.arraycopy(bytes, 0, bytes, 1, 9);
        System.out.println("bytes up by one: " + Arrays.toString(bytes));
        System.arraycopy(bytes, 3, bytes, 0, 7);
        System.out.println("bytes down by three: " + Arrays.toString(bytes));

        char[] chars = "abcdefghij".toCharArray();
        System.arraycopy(chars, 0, chars, 4, 6);
        System.out.println("chars up by four: " + new String(chars));
        System.arraycopy(chars, 1, chars, 0, 9);
        System.out.println("chars down by one: " + new String(chars));

        int[] ints = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10};
        System.arraycopy(ints, 2, ints, 3, 7);
        System.out.println("ints up by one: " + Arrays.toString(ints));
        System.arraycopy(ints, 5, ints, 0, 5);
        System.out.println("ints down by five: " + Arrays.toString(ints));
        System.arraycopy(ints, 0, ints, 0, 10);
        System.out.println("ints onto themselves: " + Arrays.toString(ints));

        long[] longs = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10};
        System.arraycopy(longs, 0, longs, 2, 8);
        System.out.println("longs up by two: " + Arrays.toString(longs));
        System.arraycopy(longs, 2, longs, 1, 8);
        System.out.println("longs down by one: " + Arrays.toString(longs));

        String[] strings = {"a", "b", "c", "d", "e", "f"};
        System.arraycopy(strings, 0, strings, 1, 5);
        System.out.println("strings up by one: " + Arrays.toString(strings));
        System.arraycopy(strings, 2, strings, 0, 4);
        System.out.println("strings down by two: " + Arrays.toString(strings));

        // as a list does it when it takes an element out and puts one in
        Object[] elements = {"p", "q", "r", "s", null, null};
        System.arraycopy(elements, 1, elements, 0, 3);
        elements[3] = null;
        System.arraycopy(elements, 0, elements, 1, 3);
        elements[0] = "o";
        System.out.println("out and in: " + Arrays.toString(elements));
    }

    // Arrays of references. Two arrays of one type, and an array of Object with any other, are
    // copied with no look at the elements. So are two types of which one takes all that the
    // other has. Anything else is copied element by element, as far as the elements fit.
    private static void references() {
        String[] strings = {"one", "two", null, "four"};
        String[] sameType = new String[5];
        System.arraycopy(strings, 0, sameType, 1, 4);
        System.out.println("String[] to String[]: " + Arrays.toString(sameType));

        Object[] objects = new Object[4];
        System.arraycopy(strings, 0, objects, 0, 4);
        System.out.println("String[] to Object[]: " + Arrays.toString(objects));

        // twice and more: the first time finds out, the others have the answer
        for (int round = 0; round < 3; round++) {
            CharSequence[] sequences = new CharSequence[4];
            System.arraycopy(strings, 0, sequences, 0, 4);
            Comparable<?>[] comparables = new Comparable<?>[4];
            System.arraycopy(strings, 0, comparables, 0, 4);
            Number[] numbers = new Number[3];
            System.arraycopy(new Integer[]{1, 2, 3}, 0, numbers, 0, 3);
            Shape[] shapes = new Shape[2];
            System.arraycopy(new Circle[]{new Circle(), null}, 0, shapes, 0, 2);
            System.out.println("to the type above, round " + round + ": " + Arrays.toString(sequences)
                    + " " + Arrays.toString(comparables) + " " + Arrays.toString(numbers)
                    + " " + Arrays.toString(shapes));
        }

        // down to a type that takes only some objects: each element is looked at
        for (int round = 0; round < 3; round++) {
            Object[] holdsStrings = {"x", null, "z"};
            String[] narrowed = new String[3];
            System.arraycopy(holdsStrings, 0, narrowed, 0, 3);
            Shape[] shapes = {new Circle(), new Circle(), null};
            Circle[] circles = new Circle[3];
            System.arraycopy(shapes, 0, circles, 0, 3);
            System.out.println("to the type below, round " + round + ": " + Arrays.toString(narrowed)
                    + " " + Arrays.toString(circles));
        }

        // the elements before the one that does not fit are copied, and the others are not
        for (int round = 0; round < 2; round++) {
            Shape[] mixed = {new Circle(), new Circle(), new Square(), new Circle()};
            Circle[] circles = new Circle[4];
            try {
                System.arraycopy(mixed, 0, circles, 0, 4);
                System.out.println("a square among the circles was copied");
            } catch (ArrayStoreException e) {
                System.out.println("a square among the circles, round " + round + ": "
                        + Arrays.toString(circles) + " " + e.getMessage());
            }
        }

        // two types that have nothing to do with each other, with only nulls to copy
        Integer[] noIntegers = new Integer[3];
        String[] noStrings = {"kept", "kept", "kept"};
        System.arraycopy(noIntegers, 0, noStrings, 0, 3);
        System.out.println("nulls of another type: " + Arrays.toString(noStrings));
        try {
            System.arraycopy(new Integer[]{null, 7, null}, 0, noStrings, 0, 3);
            System.out.println("an Integer among the strings was copied");
        } catch (ArrayStoreException e) {
            System.out.println("an Integer among the strings: " + Arrays.toString(noStrings) + " " + e.getMessage());
        }
    }

    // An array of arrays is an array of references.
    private static void arraysOfArrays() {
        int[][] grid = {{1, 2}, {3}, null, {}};
        int[][] sameType = new int[4][];
        System.arraycopy(grid, 0, sameType, 0, 4);
        System.out.println("int[][] to int[][]: " + Arrays.deepToString(sameType) + " " + (sameType[0] == grid[0]));

        Object[] objects = new Object[4];
        System.arraycopy(grid, 0, objects, 0, 4);
        System.out.println("int[][] to Object[]: " + Arrays.deepToString(objects));

        Cloneable[] cloneables = new Cloneable[4];
        System.arraycopy(grid, 0, cloneables, 0, 4);
        System.out.println("int[][] to Cloneable[]: " + Arrays.deepToString(cloneables));

        Object[] holdsRows = {new int[]{5}, null, new int[]{6, 7}};
        int[][] rows = new int[3][];
        System.arraycopy(holdsRows, 0, rows, 0, 3);
        System.out.println("Object[] to int[][]: " + Arrays.deepToString(rows));

        String[][] words = {{"a", "b"}, {"c"}};
        Object[][] objectRows = new Object[2][];
        System.arraycopy(words, 0, objectRows, 0, 2);
        CharSequence[][] sequenceRows = new CharSequence[2][];
        System.arraycopy(words, 0, sequenceRows, 0, 2);
        System.out.println("String[][] to the types above: " + Arrays.deepToString(objectRows)
                + " " + Arrays.deepToString(sequenceRows));

        Object[] holdsOtherRows = {new int[]{8}, new long[]{9}};
        try {
            System.arraycopy(holdsOtherRows, 0, rows, 0, 2);
            System.out.println("a long[] among the int[] was copied");
        } catch (ArrayStoreException e) {
            System.out.println("a long[] among the int[]: " + Arrays.deepToString(rows) + " " + e.getMessage());
        }
    }

    // What the types of the two arrays refuse before an element is looked at, and the bounds.
    private static void refused() {
        refuse("no source", null, 0, new int[1], 0, 1);
        refuse("no destination", new int[1], 0, null, 0, 1);
        refuse("a source that is no array", "text", 0, new int[1], 0, 1);
        refuse("a destination that is no array", new int[1], 0, new Circle(), 0, 1);
        refuse("neither is an array", Integer.valueOf(1), 0, "text", 0, 1);
        refuse("int[] to long[]", new int[2], 0, new long[2], 0, 2);
        refuse("short[] to char[]", new short[2], 0, new char[2], 0, 2);
        refuse("byte[] to boolean[]", new byte[2], 0, new boolean[2], 0, 2);
        refuse("float[] to int[]", new float[2], 0, new int[2], 0, 2);
        refuse("int[] to Integer[]", new int[2], 0, new Integer[2], 0, 2);
        refuse("Object[] to int[]", new Object[2], 0, new int[2], 0, 2);
        refuse("int[][] to int[]", new int[2][], 0, new int[2], 0, 2);
        refuse("int[] to int[][]", new int[2], 0, new int[2][], 0, 2);
        refuse("a source index below zero", new int[3], -1, new int[3], 0, 1);
        refuse("a destination index below zero", new String[3], 0, new String[3], -2, 1);
        refuse("a length below zero", new long[3], 0, new long[3], 0, -1);
        refuse("past the end of the source", new char[3], 2, new char[9], 0, 2);
        refuse("past the end of the destination", new Object[9], 0, new String[3], 2, 2);
        refuse("no element, past the end", new int[3], 4, new int[3], 0, 0);
        // the types are looked at before the bounds are
        refuse("int[] to long[], below zero", new int[2], -1, new long[2], 0, 2);
    }

    private static void refuse(String what, Object src, int srcPos, Object dest, int destPos, int length) {
        try {
            System.arraycopy(src, srcPos, dest, destPos, length);
            System.out.println(what + ": copied");
        } catch (RuntimeException e) {
            System.out.println(what + ": " + e.getClass().getSimpleName() + " " + e.getMessage());
        }
    }

    // A clone of an array has the elements of the array, and is another array.
    private static void clones() {
        byte[] bytes = {1, -2, 3};
        byte[] bytesClone = bytes.clone();
        bytes[0] = 9;
        char[] chars = {'x', 'y'};
        char[] charsClone = chars.clone();
        chars[1] = '!';
        long[] longs = {Long.MAX_VALUE, 2};
        long[] longsClone = longs.clone();
        longs[1] = 0;
        double[] doubles = {1.25, Double.NaN};
        double[] doublesClone = doubles.clone();
        doubles[0] = 0;
        String[] strings = {"s", null};
        String[] stringsClone = strings.clone();
        strings[0] = "changed";
        int[][] grid = {{1}, {2, 3}};
        int[][] gridClone = grid.clone();
        grid[0] = null;
        System.out.println("clones: " + Arrays.toString(bytesClone) + " " + Arrays.toString(charsClone)
                + " " + Arrays.toString(longsClone) + " " + Arrays.toString(doublesClone)
                + " " + Arrays.toString(stringsClone) + " " + Arrays.deepToString(gridClone)
                + " " + stringsClone.getClass().getSimpleName() + " " + gridClone.getClass().getSimpleName()
                + " " + new int[0].clone().length);
    }

    // Many bytes, from a place and to a place that are not at the start of a word.
    private static void manyBytes() {
        byte[] source = new byte[100_000];
        for (int i = 0; i < source.length; i++) {
            source[i] = (byte) (i * 31 + 7);
        }
        byte[] copy = new byte[100_010];
        System.arraycopy(source, 3, copy, 5, 99_990);
        long sum = 0;
        for (int i = 0; i < copy.length; i++) {
            sum = sum * 131 + copy[i];
        }
        System.out.println("many bytes: " + sum + " " + copy[4] + " " + copy[5] + " " + copy[99_994] + " " + copy[99_995]);

        System.arraycopy(copy, 5, copy, 6, 99_990);
        System.arraycopy(copy, 1001, copy, 1000, 90_000);
        sum = 0;
        for (int i = 0; i < copy.length; i++) {
            sum = sum * 131 + copy[i];
        }
        System.out.println("many bytes, onto themselves: " + sum);
    }

    private static int[] codes(char[] chars) {
        int[] codes = new int[chars.length];
        for (int i = 0; i < chars.length; i++) {
            codes[i] = chars[i];
        }
        return codes;
    }
}
