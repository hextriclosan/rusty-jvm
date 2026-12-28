package samples.arrays.blocks;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/**
 * Arrays of every type of element and of every length around a word: the elements of an array
 * lie behind its length in one block, the last of them at its end, and nothing of an array is
 * part of another.
 */
public class ArrayBlocksExample {
    public static void main(String[] args) {
        lengthsAroundAWord();
        neighbours();
        copies();
        arraysOfArrays();
        large();
        heldThroughCollections();
    }

    /** The first and the last element of an array of each type and of each length up to 33. */
    static void lengthsAroundAWord() {
        long sum = 0;
        int zeros = 0;
        for (int length = 0; length <= 33; length++) {
            boolean[] booleans = new boolean[length];
            byte[] bytes = new byte[length];
            char[] chars = new char[length];
            short[] shorts = new short[length];
            int[] ints = new int[length];
            float[] floats = new float[length];
            long[] longs = new long[length];
            double[] doubles = new double[length];
            String[] strings = new String[length];
            sum += booleans.length + bytes.length + chars.length + shorts.length + ints.length
                    + floats.length + longs.length + doubles.length + strings.length;
            if (length == 0) {
                continue;
            }
            int last = length - 1;
            booleans[last] = true;
            bytes[0] = Byte.MIN_VALUE;
            bytes[last] = (byte) (length - 100);
            chars[0] = Character.MAX_VALUE;
            chars[last] = (char) (60000 + length);
            shorts[0] = Short.MIN_VALUE;
            shorts[last] = (short) -length;
            ints[0] = Integer.MIN_VALUE;
            ints[last] = -length;
            floats[last] = length + 0.5f;
            longs[0] = Long.MIN_VALUE;
            longs[last] = Long.MAX_VALUE - length;
            doubles[last] = -length - 0.25;
            strings[last] = "s" + length;
            sum += (booleans[last] ? 1 : 0) + bytes[last] + chars[last] + shorts[last]
                    + ints[last] + (long) (floats[last] * 2) + (longs[last] >> 40)
                    + (long) (doubles[last] * 4) + strings[last].length();
            if (length > 1) {
                sum += bytes[0] + chars[0] + shorts[0] + (ints[0] >> 16) + (longs[0] >> 50);
            }
            // what was not written is as it was made
            for (int i = 1; i < last; i++) {
                if (!booleans[i] && bytes[i] == 0 && chars[i] == 0 && shorts[i] == 0
                        && ints[i] == 0 && floats[i] == 0 && longs[i] == 0 && doubles[i] == 0
                        && strings[i] == null) {
                    zeros++;
                }
            }
        }
        System.out.println("arrays of nine types of element and of every length up to 33: "
                + sum + ", untouched elements " + zeros);
    }

    /** Arrays made one after the other, each written to its last element and past it. */
    static void neighbours() {
        List<byte[]> made = new ArrayList<>();
        for (int i = 0; i < 200; i++) {
            byte[] bytes = new byte[i % 19];
            Arrays.fill(bytes, (byte) i);
            made.add(bytes);
        }
        int right = 0;
        int past = 0;
        for (int i = 0; i < made.size(); i++) {
            byte[] bytes = made.get(i);
            boolean whole = bytes.length == i % 19;
            for (byte element : bytes) {
                whole &= element == (byte) i;
            }
            if (whole) {
                right++;
            }
            try {
                bytes[bytes.length] = 1;
            } catch (ArrayIndexOutOfBoundsException e) {
                past++;
            }
        }
        System.out.println("two hundred arrays, each filled to its end: " + right
                + " as they were filled, " + past + " refused an element past the end");
    }

    static void copies() {
        long[] longs = {1, -2, Long.MAX_VALUE};
        long[] copied = longs.clone();
        copied[1] = 5;
        char[] chars = "seventeen letters".toCharArray();
        char[] part = Arrays.copyOfRange(chars, 4, 13);
        char[] longer = Arrays.copyOf(chars, 20);
        short[] shorts = new short[9];
        System.arraycopy(new short[] {1, 2, 3, 4, 5}, 1, shorts, 6, 3);
        Object[] objects = {"a", 1, null};
        Object[] sameObjects = objects.clone();
        System.out.println("copies: " + Arrays.toString(copied) + " of " + Arrays.toString(longs)
                + ", " + new String(part) + ", " + longer.length + " " + (int) longer[19] + " "
                + longer[16] + ", " + Arrays.toString(shorts) + ", " + Arrays.equals(objects,
                sameObjects) + " " + (objects != sameObjects) + " " + Arrays.hashCode(chars));
    }

    static void arraysOfArrays() {
        int[][] triangle = new int[9][];
        for (int row = 0; row < triangle.length; row++) {
            triangle[row] = new int[row];
            for (int column = 0; column < row; column++) {
                triangle[row][column] = row * 10 + column;
            }
        }
        long[][][] cube = new long[3][5][7];
        cube[2][4][6] = -1;
        cube[0][0][0] = 1;
        long sum = 0;
        for (int[] row : triangle) {
            for (int cell : row) {
                sum += cell;
            }
        }
        for (long[][] plane : cube) {
            for (long[] row : plane) {
                for (long cell : row) {
                    sum += cell * 1000;
                }
                sum += row.length;
            }
        }
        System.out.println("arrays of arrays: " + sum + " " + triangle[8].length + " "
                + triangle[0].length + " " + Arrays.toString(triangle[3]) + " " + cube[2][4][6]);
    }

    /** An array of which little is written to, and one written to all over. */
    static void large() {
        long[] sparse = new long[2_000_000];
        sparse[1_999_999] = 7;
        sparse[1_000_000] = -7;
        byte[] dense = new byte[30_001];
        for (int i = 0; i < dense.length; i += 100) {
            dense[i] = (byte) (i / 100);
        }
        long sum = 0;
        for (int i = 0; i < dense.length; i++) {
            sum += dense[i];
        }
        System.out.println("large arrays: " + sparse.length + " " + sparse[0] + " "
                + sparse[1_000_000] + " " + sparse[1_999_999] + ", " + dense.length + " " + sum
                + " " + dense[30_000]);
    }

    static void heldThroughCollections() {
        List<Object> held = new ArrayList<>();
        for (int round = 0; round < 8; round++) {
            for (int i = 0; i < 300; i++) {
                int length = (i + round) % 23;
                Object made;
                switch (i % 4) {
                    case 0: made = filled(new byte[length], i); break;
                    case 1: made = filled(new long[length], i); break;
                    case 2: made = filled(new char[length], i); break;
                    default: made = new String[length]; break;
                }
                if (i % 7 == round) {
                    held.add(made);
                }
            }
            System.gc();
        }
        long sum = 0;
        for (Object array : held) {
            if (array instanceof byte[]) {
                for (byte element : (byte[]) array) {
                    sum += element;
                }
            } else if (array instanceof long[]) {
                for (long element : (long[]) array) {
                    sum += element >> 32;
                }
            } else if (array instanceof char[]) {
                for (char element : (char[]) array) {
                    sum += element;
                }
            } else {
                sum += 1000L * ((String[]) array).length;
            }
        }
        System.out.println("arrays held while the ones around them were collected: "
                + held.size() + " " + sum);
    }

    static byte[] filled(byte[] array, int with) {
        Arrays.fill(array, (byte) with);
        return array;
    }

    static long[] filled(long[] array, int with) {
        Arrays.fill(array, ((long) with << 32) | with);
        return array;
    }

    static char[] filled(char[] array, int with) {
        Arrays.fill(array, (char) (with + 40000));
        return array;
    }
}
