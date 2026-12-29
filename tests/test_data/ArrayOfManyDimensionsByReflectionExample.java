package samples.reflection.arrays.manydimensions;

import java.lang.reflect.Array;
import java.util.Arrays;

/**
 * {@code Array.newInstance(Class, int...)}: arrays of arrays whose type is known only as the
 * program runs, of primitives and of objects, on top of a component type that is a type of
 * arrays itself, with lengths of zero, and the arguments that it refuses. The arrays with one
 * dimension that {@code Array.newInstance(Class, int)} makes are there to compare with.
 */
public class ArrayOfManyDimensionsByReflectionExample {
    interface Shape {
    }

    enum Color {
        RED, GREEN
    }

    public static void main(String[] args) {
        primitives();
        objects();
        onTopOfArrays();
        lengthsOfZero();
        oneDimension();
        manyDimensions();
        refused();
    }

    private static void primitives() {
        int[][] ints = (int[][]) Array.newInstance(int.class, 2, 3);
        ints[1][2] = 7;
        say("int, 2 by 3", ints);
        // the rows are arrays of their own
        say("rows of their own", ints[0] != ints[1] && ints[0][2] == 0);

        long[][][] longs = (long[][][]) Array.newInstance(long.class, 2, 1, 2);
        longs[1][0][1] = Long.MIN_VALUE;
        say("long, 2 by 1 by 2", longs);

        say("boolean", Array.newInstance(boolean.class, 1, 2));
        say("byte", Array.newInstance(byte.class, 2, 1));
        say("short", Array.newInstance(short.class, 1, 1));
        say("char", ((char[][]) Array.newInstance(char.class, 1, 2))[0].length);
        say("float", Array.newInstance(float.class, 2, 2));
        say("double", Array.newInstance(double.class, 1, 3));
    }

    private static void objects() {
        String[][] strings = (String[][]) Array.newInstance(String.class, 2, 2);
        strings[0][1] = "set";
        say("String, 2 by 2", strings);

        Object[][][] objects = (Object[][][]) Array.newInstance(Object.class, 1, 2, 1);
        objects[0][1][0] = strings;
        say("Object, 1 by 2 by 1", objects.length + " " + objects[0].length + " " + objects[0][1].length
                + " " + (objects[0][1][0] == strings));

        say("an interface", Array.newInstance(Shape.class, 2, 1));
        Color[][] colors = (Color[][]) Array.newInstance(Color.class, 1, 2);
        colors[0][0] = Color.GREEN;
        say("an enum", colors);
        say("Integer", Array.newInstance(Integer.class, 3, 0));

        // an array of the type takes what the type takes, and nothing else
        try {
            Object[][] asObjects = strings;
            asObjects[0] = new Integer[2];
            say("an Integer[] among the String[]", "stored");
        } catch (ArrayStoreException e) {
            say("an Integer[] among the String[]", e.getMessage());
        }
    }

    // A component type that is a type of arrays: the dimensions go on top of its own, and the
    // innermost arrays are not made.
    private static void onTopOfArrays() {
        int[][][] ints = (int[][][]) Array.newInstance(int[].class, 2, 2);
        say("int[], 2 by 2", ints);
        ints[1][0] = new int[]{5};
        say("  with a row", ints);

        Object grid = Array.newInstance(String[][].class, 1, 1);
        say("String[][], 1 by 1", grid);

        Object one = Array.newInstance(double[].class, new int[]{3});
        say("double[], 3", one);
    }

    // A length of zero leaves the arrays below it unmade. The type has all its dimensions.
    private static void lengthsOfZero() {
        say("0 by 7", Array.newInstance(double.class, 0, 7));
        say("2 by 0 by 5", Array.newInstance(String.class, 2, 0, 5));
        say("2 by 2 by 0", Array.newInstance(int.class, 2, 2, 0));
        say("0", Array.newInstance(Shape.class, new int[]{0}));
    }

    // The same type, whichever of the two makes it.
    private static void oneDimension() {
        Object byMany = Array.newInstance(long.class, new int[]{4});
        Object byOne = Array.newInstance(long.class, 4);
        say("one dimension, of the two", byMany.getClass() == byOne.getClass());
        say("one dimension", byMany);
        say("one dimension of arrays, of the two",
                Array.newInstance(int[].class, new int[]{2}).getClass() == Array.newInstance(int[].class, 2).getClass());
        say("of the type that the program has", Array.newInstance(int.class, 1, 1).getClass() == int[][].class);
    }

    // As many dimensions as an array can have, and one more.
    private static void manyDimensions() {
        int[] ones = new int[255];
        Arrays.fill(ones, 1);
        Object deepest = Array.newInstance(int.class, ones);
        String name = deepest.getClass().getName();
        say("255 dimensions", name.length() + " " + name.substring(250));
        int depth = 0;
        Object level = deepest;
        while (level instanceof Object[] array) {
            level = array[0];
            depth++;
        }
        say("  levels of arrays of arrays", depth + " " + ((int[]) level).length);

        int[] onTop = new int[254];
        Arrays.fill(onTop, 1);
        say("254 on top of int[]", Array.newInstance(int[].class, onTop).getClass().getName().length());
    }

    private static void refused() {
        refuse("no component type", null, 2, 2);
        refuse("no dimensions", int.class, (int[]) null);
        refuse("neither", null, (int[]) null);
        refuse("no dimension", int.class);
        refuse("void", void.class, 2, 2);
        refuse("void, with a dimension below zero", void.class, 2, -2);
        refuse("a dimension below zero", String.class, 2, -3);
        refuse("the first dimension below zero", String.class, -1, 2);
        refuse("below zero after a zero", long.class, 2, 0, -5);
        refuse("the least int", int.class, 1, Integer.MIN_VALUE);
        refuse("256 dimensions", int.class, new int[256]);
        refuse("256 dimensions, one below zero", int.class, belowZero(256));
        refuse("255 on top of int[]", int[].class, new int[255]);
        refuse("255 on top of int[], one below zero", int[].class, belowZero(255));
        refuse("1 on top of 255", Array.newInstance(int.class, new int[255]).getClass(), 1);
        // and of the one that takes a single length
        try {
            say("one length, void", Array.newInstance(void.class, 3));
        } catch (RuntimeException e) {
            say("one length, void", e.getClass().getSimpleName() + " " + e.getMessage());
        }
        try {
            say("one length below zero, void", Array.newInstance(void.class, -1));
        } catch (RuntimeException e) {
            say("one length below zero, void", e.getClass().getSimpleName() + " " + e.getMessage());
        }
        try {
            say("one length, no component type", Array.newInstance(null, 3));
        } catch (RuntimeException e) {
            say("one length, no component type", e.getClass().getSimpleName() + " " + e.getMessage());
        }
        try {
            say("one length below zero, no component type", Array.newInstance(null, -3));
        } catch (RuntimeException e) {
            say("one length below zero, no component type", e.getClass().getSimpleName() + " " + e.getMessage());
        }
        try {
            say("one length, on top of 255", Array.newInstance(Array.newInstance(int.class, new int[255]).getClass(), 1));
        } catch (RuntimeException e) {
            say("one length, on top of 255", e.getClass().getSimpleName() + " " + e.getMessage());
        }
    }

    private static int[] belowZero(int dimensions) {
        int[] lengths = new int[dimensions];
        lengths[dimensions - 1] = -9;
        return lengths;
    }

    private static void refuse(String what, Class<?> componentType, int... dimensions) {
        try {
            Object made = Array.newInstance(componentType, dimensions);
            say(what, "made " + made.getClass().getName());
        } catch (RuntimeException e) {
            say(what, e.getClass().getSimpleName() + " " + e.getMessage());
        }
    }

    private static void say(String what, Object value) {
        String text = value instanceof Object[] array ? Arrays.deepToString(array)
                : value instanceof long[] longs ? Arrays.toString(longs)
                : String.valueOf(value);
        String type = value != null && value.getClass().isArray() ? " " + value.getClass().getName() : "";
        System.out.println(what + ": " + text + type);
    }
}
