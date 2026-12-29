package samples.arrays.storebyclass;

import java.io.Serializable;
import java.lang.reflect.Array;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Supplier;

/**
 * What an array takes as an element is asked of the class of the object, for each type of
 * arrays. The answer is the same each time, for as many classes as come, for an array of a
 * class, of a class above it, of an interface and of arrays, and from many threads at once.
 */
public class ArrayStoreByClassExample {

    interface Shape { }
    interface Round extends Shape { }
    static class Circle implements Round { }
    static class Ball extends Circle { }
    static class Square implements Shape { }
    static class Cube extends Square implements Serializable { }
    static class Line implements Shape, Comparable<Line> {
        public int compareTo(Line other) { return 0; }
    }
    static class Text { }
    enum Color { RED, GREEN }
    record Point(int x, int y) implements Shape { }

    /** What a store of `value` at `index` of `array` comes to. */
    static String store(Object[] array, int index, Object value) {
        try {
            array[index] = value;
            return "taken";
        } catch (ArrayStoreException refused) {
            return "ArrayStoreException: " + refused.getMessage();
        } catch (ArrayIndexOutOfBoundsException outside) {
            return "ArrayIndexOutOfBoundsException: " + outside.getMessage();
        } catch (NullPointerException noArray) {
            return "NullPointerException";
        }
    }

    /** The objects of `values` that `array` takes, as a line of `+` and `-`. */
    static String taken(Object[] array, Object[] values) {
        StringBuilder line = new StringBuilder();
        for (Object value : values) {
            try {
                array[0] = value;
                line.append('+');
            } catch (ArrayStoreException refused) {
                line.append('-');
            }
        }
        return line.toString();
    }

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    public static void main(String[] args) throws Exception {
        Runnable lambda = () -> { };
        Supplier<String> supplier = () -> "supplied";
        Object[] values = {
                new Circle(), new Ball(), new Square(), new Cube(), new Line(), new Text(), Color.RED,
                new Point(1, 2), "text", 7, 8L, new int[1], new String[1], new Shape[1], new Circle[1][1],
                lambda, supplier, null, new Object(), new StringBuilder("built"), Shape.class, 'c',
        };

        // 1. one type of arrays, objects of many classes
        say("Object[]", taken(new Object[1], values));
        say("Shape[]", taken(new Shape[1], values));
        say("Round[]", taken(new Round[1], values));
        say("Circle[]", taken(new Circle[1], values));
        say("Ball[]", taken(new Ball[1], values));
        say("Square[]", taken(new Square[1], values));
        say("Line[]", taken(new Line[1], values));
        say("Comparable[]", taken(new Comparable[1], values));
        say("Serializable[]", taken(new Serializable[1], values));
        say("Cloneable[]", taken(new Cloneable[1], values));
        say("CharSequence[]", taken(new CharSequence[1], values));
        say("Number[]", taken(new Number[1], values));
        say("Enum[]", taken(new Enum[1], values));
        say("Record[]", taken(new Record[1], values));
        say("Runnable[]", taken(new Runnable[1], values));
        say("Class[]", taken(new Class[1], values));
        say("Object[][]", taken(new Object[1][], values));
        say("Shape[][]", taken(new Shape[1][], values));
        say("int[][]", taken(new int[1][], values));
        say("Circle[][][]", taken(new Circle[1][][], values));

        // 2. the same answers the next times, in another order of the objects and of the arrays
        Object[][] arrays = {
                new Shape[1], new Round[1], new Circle[1], new Comparable[1], new Serializable[1], new Object[1],
                new Object[1][], new CharSequence[1],
        };
        StringBuilder first = new StringBuilder();
        for (Object[] array : arrays) {
            first.append(taken(array, values)).append(' ');
        }
        int same = 0;
        for (int round = 0; round < 5; round++) {
            StringBuilder again = new StringBuilder();
            for (Object[] array : arrays) {
                again.append(taken(array, values)).append(' ');
            }
            if (again.toString().equals(first.toString())) {
                same++;
            }
        }
        say("the same in each of 5 rounds", same == 5);

        // 3. which of the faults of a store comes first
        Shape[] shapes = new Shape[2];
        Object[] asObjects = shapes;
        say("a wrong class", store(asObjects, 0, "text"));
        say("a wrong class at a wrong index", store(asObjects, 2, "text"));
        say("a wrong class at an index below zero", store(asObjects, -1, new Text()));
        say("a right class at a wrong index", store(asObjects, 5, new Circle()));
        say("no array", store(null, 0, "text"));
        say("null at a wrong index", store(asObjects, 2, null));
        say("null", store(asObjects, 1, null));
        say("an array for a shape", store(asObjects, 0, new Shape[0]));
        say("an array of ints for an array of objects", store(new Object[1][], 0, new int[0]));
        say("what the array holds after these", Arrays.toString(shapes));

        // 4. arrays made in other ways
        Object[] reflected = (Object[]) Array.newInstance(Round.class, 2);
        say("an array made by reflection", store(reflected, 0, new Ball()) + ", " + store(reflected, 1, new Square()));
        Object[] copied = Arrays.copyOf(new Object[] {"a", "b"}, 3, CharSequence[].class);
        say("an array made by a copy", store(copied, 2, new StringBuilder("c")) + ", " + store(copied, 2, 3) + ", "
                + copied.getClass().getSimpleName());
        Object[] cloned = new Circle[2].clone();
        say("a clone of an array", store(cloned, 0, new Ball()) + ", " + store(cloned, 1, new Line()));
        List<Object> list = new ArrayList<>(List.of("x", "y", 3));
        try {
            list.toArray(new String[0]);
            say("a list to an array of strings", "taken");
        } catch (ArrayStoreException refused) {
            say("a list to an array of strings", "ArrayStoreException");
        }
        list.remove(2);
        say("the list without its number", Arrays.toString(list.toArray(new CharSequence[0])));

        // 5. a copy of an array takes each element as a store does
        Object[] mixed = {new Circle(), new Ball(), new Square(), "text", new Line()};
        Shape[] target = new Shape[5];
        try {
            System.arraycopy(mixed, 0, target, 0, 5);
            say("a copy of objects into shapes", "taken");
        } catch (ArrayStoreException refused) {
            long copiedBefore = Arrays.stream(target).filter(shape -> shape != null).count();
            say("a copy of objects into shapes", "ArrayStoreException, after " + copiedBefore + " elements");
        }
        Round[] rounds = new Round[2];
        System.arraycopy(mixed, 0, rounds, 0, 2);
        say("a copy of the first two into rounds", rounds[0].getClass().getSimpleName() + " "
                + rounds[1].getClass().getSimpleName());
        int copies = 0;
        for (int round = 0; round < 100; round++) {
            Shape[] into = new Shape[3];
            System.arraycopy(mixed, 0, into, 0, 3);
            if (into[2] == mixed[2]) {
                copies++;
            }
        }
        say("a hundred copies", copies);

        // 6. stores from four threads at once, into arrays of types no thread has stored into yet
        AtomicInteger takenInAll = new AtomicInteger();
        AtomicInteger refusedInAll = new AtomicInteger();
        Thread[] threads = new Thread[4];
        for (int number = 0; number < threads.length; number++) {
            threads[number] = new Thread(() -> {
                Object[][] own = {new Cube[1], new Point[1], new Color[1], new Text[1], new Supplier[1], new Shape[1]};
                for (int round = 0; round < 5; round++) {
                    for (Object[] array : own) {
                        for (Object value : values) {
                            try {
                                array[0] = value;
                                takenInAll.incrementAndGet();
                            } catch (ArrayStoreException refused) {
                                refusedInAll.incrementAndGet();
                            }
                        }
                    }
                }
            });
            threads[number].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        say("stores of four threads", takenInAll.get() + " taken, " + refusedInAll.get() + " refused");
    }
}
