package samples.arrays.types;

import java.lang.reflect.Array;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.atomic.AtomicLong;

/**
 * What {@code newarray}, {@code anewarray} and {@code multianewarray} make when one instruction
 * runs many times: the type of the array is found once, and what is found is gone by after.
 */
public class ArrayTypesExample {
    interface Shape {
    }

    static class Square implements Shape {
    }

    /** Makes arrays of strings by a constant of its own. */
    static class Other {
        static Object[] strings(int length) {
            return new String[length];
        }

        static Object grid(int rows, int columns) {
            return new int[rows][columns];
        }
    }

    /**
     * Its instructions are run for the first time by eight threads at once, and name classes
     * that nothing named before.
     */
    static class Late {
        static class Item {
        }

        interface Mark {
        }

        static long run(int seed) {
            long sum = 0;
            for (int i = 0; i < 200; i++) {
                Item[] items = new Item[i % 5];
                Mark[][] marks = new Mark[2][i % 3];
                double[] doubles = new double[i % 7];
                Item[][][] cube = new Item[1][2][];
                sum += items.length + marks[1].length + doubles.length + cube[0].length + seed;
                if (items.getClass() != Item[].class
                        || marks.getClass() != Mark[][].class
                        || marks[0].getClass() != Mark[].class
                        || cube[0].getClass() != Item[][].class) {
                    sum += 1_000_000;
                }
            }
            return sum;
        }
    }

    public static void main(String[] args) throws Exception {
        primitives();
        references();
        sameType();
        storeCheck();
        nested();
        partlyMade();
        negativeLengths();
        keptThroughCollections();
        manyThreads();
    }

    static Object ofPrimitives(int kind, int length) {
        switch (kind) {
            case 0: return new boolean[length];
            case 1: return new char[length];
            case 2: return new float[length];
            case 3: return new double[length];
            case 4: return new byte[length];
            case 5: return new short[length];
            case 6: return new int[length];
            default: return new long[length];
        }
    }

    static void primitives() {
        StringBuilder names = new StringBuilder();
        long lengths = 0;
        for (int round = 0; round < 500; round++) {
            for (int kind = 0; kind < 8; kind++) {
                Object made = ofPrimitives(kind, round % 7);
                lengths += Array.getLength(made);
                if (round == 499) {
                    names.append(made.getClass().getName()).append(' ');
                }
            }
        }
        System.out.println("an instruction for each type of primitives, five hundred times: "
                + names + lengths);

        int[] before = null;
        boolean zeros = true;
        boolean itsOwn = true;
        for (int i = 0; i < 2000; i++) {
            int[] made = new int[4];
            for (int element : made) {
                zeros &= element == 0;
            }
            made[i % 4] = i + 1;
            itsOwn &= made != before && (before == null || before[(i - 1) % 4] == i);
            before = made;
        }
        System.out.println("an instruction makes two thousand arrays of ints: of zeros " + zeros
                + ", each its own " + itsOwn);
    }

    static Object[] ofReferences(int kind, int length) {
        switch (kind) {
            case 0: return new Object[length];
            case 1: return new String[length];
            case 2: return new Shape[length];
            case 3: return new Square[length];
            case 4: return new int[length][];
            case 5: return new String[length][];
            default: return new Shape[length][][];
        }
    }

    static void references() {
        StringBuilder names = new StringBuilder();
        long lengths = 0;
        boolean nulls = true;
        for (int round = 0; round < 500; round++) {
            for (int kind = 0; kind < 7; kind++) {
                Object[] made = ofReferences(kind, round % 6);
                lengths += made.length;
                for (Object element : made) {
                    nulls &= element == null;
                }
                if (round == 499) {
                    names.append(made.getClass().getName()).append(' ');
                }
            }
        }
        System.out.println("an instruction for each of seven types of references: " + names
                + lengths + ", of nulls " + nulls);
    }

    static void sameType() {
        List<Boolean> same = new ArrayList<>();
        // by an instruction, by a constant, by reflection and by an instruction of another class
        same.add(new String[1].getClass() == String[].class);
        same.add(new String[1].getClass() == Array.newInstance(String.class, 3).getClass());
        same.add(new String[1].getClass() == Other.strings(2).getClass());
        same.add(new String[2].clone().getClass() == String[].class);
        // an array of arrays, by each of the instructions that make one
        same.add(new int[1][].getClass() == int[][].class);
        same.add(new int[1][1].getClass() == int[][].class);
        same.add(new int[1][1].getClass() == Other.grid(2, 2).getClass());
        same.add(new int[1][1][0].getClass() == ((Object) new int[2][][]).getClass());
        // and what is not the same type
        same.add((Object) new int[2][3][0][1].getClass() == int[][].class);
        same.add((Object) new int[1].getClass() == new int[1][1][0].getClass());
        same.add((Object) new String[1].getClass() == Object[].class);
        same.add((Object) new int[1].getClass() == long[].class);
        same.add((Object) new Shape[1].getClass() == Square[].class);
        System.out.println("the type of an array is one, whatever made the array: " + same);
    }

    static void storeCheck() {
        List<String> log = new ArrayList<>();
        Object[] strings = new String[2];
        strings[0] = "kept";
        try {
            strings[1] = Integer.valueOf(1);
            log.add("stored");
        } catch (ArrayStoreException e) {
            log.add("refused " + e.getMessage());
        }
        Object[] shapes = new Shape[2];
        shapes[0] = new Square();
        try {
            shapes[1] = "text";
            log.add("stored");
        } catch (ArrayStoreException e) {
            log.add("refused " + e.getMessage());
        }
        Object[] rows = new int[2][];
        rows[0] = new int[3];
        try {
            rows[1] = new long[3];
            log.add("stored");
        } catch (ArrayStoreException e) {
            log.add("refused " + e.getMessage());
        }
        Object[] grid = new String[2][2];
        grid[0] = new String[5];
        try {
            grid[1] = new Object[2];
            log.add("stored");
        } catch (ArrayStoreException e) {
            log.add("refused " + e.getMessage());
        }
        System.out.println("an array takes what its type says: " + log + ", and holds "
                + strings[0] + " " + (shapes[0] instanceof Square) + " "
                + ((int[]) rows[0]).length + " " + ((String[]) grid[0]).length);
    }

    static long cells(long[][][] made) {
        long cells = 0;
        for (long[][] plane : made) {
            cells += 100;
            for (long[] row : plane) {
                cells += 10 + row.length;
                for (long cell : row) {
                    cells += 1000 * cell;
                }
            }
        }
        return cells;
    }

    static void nested() {
        int[][] grid = new int[2][3];
        String[][][] cube = new String[2][3][4];
        System.out.println("arrays of arrays: " + grid.getClass().getName() + " of "
                + grid[1].getClass().getName() + ", " + grid.length + " by " + grid[1].length
                + "; " + cube.getClass().getName() + " of " + cube[1].getClass().getName()
                + " of " + cube[1][2].getClass().getName() + ", " + cube.length + " by "
                + cube[1].length + " by " + cube[1][2].length);

        grid[0][1] = 5;
        cube[1][2][3] = "last";
        System.out.println("each row is its own: " + (grid[0] != grid[1]) + " "
                + (cube[0] != cube[1]) + " " + (cube[1][1] != cube[1][2]) + ", " + grid[0][1]
                + " " + grid[1][1] + " " + cube[1][2][3] + " " + cube[0][2][3] + " "
                + cube[1][1][3]);

        long cells = 0;
        for (int i = 0; i < 2000; i++) {
            long[][][] made = new long[i % 4][i % 3][i % 5];
            cells += cells(made);
            if (made.length > 0 && made[0].length > 0 && made[0][0].length > 0) {
                // what the next ones are made without
                made[made.length - 1][made[0].length - 1][made[0][0].length - 1] = 1;
            }
        }
        System.out.println("an instruction makes two thousand arrays of arrays of arrays: "
                + cells);
    }

    static void partlyMade() {
        int[][][] partly = new int[2][3][];
        long[][] none = new long[0][5];
        long[][][] middle = new long[3][0][5];
        Object[][] empty = new Object[1][0];
        System.out.println("arrays made down to a level: " + partly.getClass().getName() + " "
                + partly[1].getClass().getName() + " " + partly[1].length + " " + partly[1][2]
                + ", " + none.getClass().getName() + " " + none.length + ", "
                + middle.getClass().getName() + " " + middle.length + " "
                + middle[2].getClass().getName() + " " + middle[2].length + ", "
                + empty[0].getClass().getName() + " " + empty[0].length);
    }

    static Object withLengths(int kind, int first, int second) {
        switch (kind) {
            case 0: return new int[first];
            case 1: return new String[first];
            case 2: return new int[first][];
            case 3: return new int[first][second];
            default: return new String[first][second][1];
        }
    }

    static void negativeLengths() {
        int[][] asked = {
            {0, -1, 0}, {1, -2, 0}, {2, -3, 0}, {3, -4, 1}, {3, 2, -5}, {3, 0, -6}, {4, -7, -8},
            {4, 1, -9}, {4, 0, 0},
        };
        List<String> log = new ArrayList<>();
        for (int[] lengths : asked) {
            try {
                Object made = withLengths(lengths[0], lengths[1], lengths[2]);
                log.add("made " + made.getClass().getName());
            } catch (NegativeArraySizeException e) {
                log.add(e.getMessage());
            }
        }
        System.out.println("a length below zero is refused: " + log);

        int made = 0;
        int refused = 0;
        for (int i = 0; i < 600; i++) {
            try {
                Object array = withLengths(i % 5, i % 3 - 1, i % 4 - 1);
                made += Array.getLength(array) + 1;
            } catch (NegativeArraySizeException e) {
                refused++;
            }
        }
        System.out.println("an instruction that refused a length makes the next array: made "
                + made + ", refused " + refused);
    }

    static void keptThroughCollections() {
        List<int[][]> grids = new ArrayList<>();
        List<String[][]> names = new ArrayList<>();
        for (int i = 0; i < 300; i++) {
            int[][] grid = new int[2][8];
            grid[1][7] = i;
            String[][] name = new String[2][2];
            name[1][1] = "n" + i;
            grids.add(grid);
            names.add(name);
            // what nothing holds
            Object[] dropped = new Object[16];
            dropped[3] = new long[4][4];
            if (i % 100 == 99) {
                System.gc();
            }
        }
        long sum = 0;
        boolean whole = true;
        for (int i = 0; i < 300; i++) {
            sum += grids.get(i)[1][7] + grids.get(i)[0].length;
            whole &= names.get(i)[1][1].equals("n" + i) && names.get(i)[0][1] == null
                    && grids.get(i)[0][7] == 0;
        }
        System.out.println("arrays of arrays that are held stay as they were made: " + sum + " "
                + whole);
    }

    static void manyThreads() throws Exception {
        CountDownLatch ready = new CountDownLatch(8);
        CountDownLatch go = new CountDownLatch(1);
        AtomicLong sum = new AtomicLong();
        Thread[] threads = new Thread[8];
        for (int number = 0; number < threads.length; number++) {
            int seed = number;
            threads[number] = new Thread(() -> {
                ready.countDown();
                try {
                    go.await();
                } catch (InterruptedException e) {
                    throw new IllegalStateException(e);
                }
                sum.addAndGet(Late.run(seed));
            });
            threads[number].start();
        }
        ready.await();
        go.countDown();
        for (Thread thread : threads) {
            thread.join();
        }
        System.out.println("eight threads making arrays by instructions none ran before: "
                + sum.get());
    }
}
