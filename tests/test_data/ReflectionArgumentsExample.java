package samples.reflection.arguments;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;

/**
 * The arguments and the result of a call by reflection, before anything of java.lang.invoke
 * is in use: then the JDK calls a method by a native of the VM, which opens the boxes of the
 * arguments and makes the box of the result itself.
 *
 * <p>Nothing here joins strings with {@code +} or makes a lambda: either would bring
 * java.lang.invoke in, and the JDK would call by method handles from then on.
 */
public class ReflectionArgumentsExample {

    interface Named {
        String name();
    }

    static class Shape implements Named {
        final int sides;

        public Shape(int sides, long scale, String label) {
            this.sides = sides + (int) scale + label.length();
        }

        public Shape(char letter) {
            this.sides = letter;
        }

        public Shape(double ratio, float part, short count, byte small, boolean flag) {
            this.sides = (int) (ratio * 4) + (int) (part * 2) + count + small + (flag ? 1000 : 0);
        }

        public String name() {
            return "shape";
        }

        int more(int by) {
            return sides + by;
        }

        long scaled(long by, double ratio) {
            return (long) (sides * by * ratio);
        }
    }

    static class Square extends Shape {
        public Square() {
            super(4, 0L, "");
        }

        @Override
        public String name() {
            return "square";
        }

        @Override
        int more(int by) {
            return sides + 2 * by;
        }
    }

    // a method for each primitive type of a parameter
    static String z(boolean value) { return String.valueOf(value); }
    static String b(byte value) { return String.valueOf(value); }
    static String c(char value) { return String.valueOf((int) value); }
    static String s(short value) { return String.valueOf(value); }
    static String i(int value) { return String.valueOf(value); }
    static String j(long value) { return String.valueOf(value); }
    static String f(float value) { return String.valueOf(value); }
    static String d(double value) { return String.valueOf(value); }

    // and one for each primitive type of a result
    static boolean not(boolean value) { return !value; }
    static byte nextByte(byte value) { return (byte) (value + 1); }
    static char nextChar(char value) { return (char) (value + 1); }
    static short nextShort(short value) { return (short) (value + 1); }
    static int twice(int value) { return 2 * value; }
    static long squared(long value) { return value * value; }
    static float half(float value) { return value / 2; }
    static double third(double value) { return value / 3; }
    static void nothing(int value) { }
    static String same(String value) { return value; }

    static String all(boolean z, byte b, char c, short s, int i, long j, float f, double d, String t) {
        return String.valueOf(z).concat(" ").concat(String.valueOf(b)).concat(" ")
                .concat(String.valueOf(c)).concat(" ").concat(String.valueOf(s)).concat(" ")
                .concat(String.valueOf(i)).concat(" ").concat(String.valueOf(j)).concat(" ")
                .concat(String.valueOf(f)).concat(" ").concat(String.valueOf(d)).concat(" ").concat(t);
    }

    static String object(Object value) { return String.valueOf(value); }
    static String text(String value) { return value == null ? "no text" : value.concat("!"); }
    static String named(Named value) { return value == null ? "no name" : value.name(); }
    static String shape(Shape value) { return value == null ? "no shape" : value.name(); }
    static String number(Number value) { return value == null ? "no number" : String.valueOf(value.intValue()); }
    static String ints(int[] values) { return values == null ? "no ints" : String.valueOf(values.length); }
    static String objects(Object[] values) { return values == null ? "no objects" : String.valueOf(values.length); }
    static String texts(String[][] values) { return values == null ? "no texts" : String.valueOf(values.length); }
    static String none() { return "none"; }

    static Method of(String name, Class<?>... types) throws Exception {
        return ReflectionArgumentsExample.class.getDeclaredMethod(name, types);
    }

    /** What a call gives: its result, or the exception that tells why there was no call. */
    static String call(Method method, Object on, Object... arguments) {
        try {
            return String.valueOf(method.invoke(on, arguments));
        } catch (IllegalArgumentException refused) {
            return told(refused);
        } catch (Throwable other) {
            return other.getClass().getName();
        }
    }

    static String make(Constructor<?> constructor, Object... arguments) {
        try {
            return String.valueOf(((Shape) constructor.newInstance(arguments)).sides);
        } catch (IllegalArgumentException refused) {
            return told(refused);
        } catch (Throwable other) {
            return other.getClass().getName();
        }
    }

    /**
     * Why a call was refused. Where a primitive value is asked for and null is given, the
     * words are those of an exception inside the JDK, and they are not told here.
     */
    static String told(IllegalArgumentException refused) {
        if (refused.getMessage() == null || refused.getCause() instanceof NullPointerException) {
            return "refused";
        }
        return "refused (".concat(refused.getMessage()).concat(")");
    }

    static void say(String what, String... told) {
        System.out.print(what);
        System.out.print(":");
        for (String one : told) {
            System.out.print(" ");
            System.out.print(one);
        }
        System.out.println();
    }

    /** The class of a result and its value. */
    static String boxOf(Method method, Object argument) throws Exception {
        Object result = method.invoke(null, argument);
        if (result == null) {
            return "null";
        }
        String name = result.getClass().getName();
        return name.substring(name.lastIndexOf('.') + 1).concat(" ").concat(String.valueOf(result));
    }

    public static void main(String[] args) throws Exception {
        Method[] takers = {
            of("z", boolean.class), of("b", byte.class), of("c", char.class), of("s", short.class),
            of("i", int.class), of("j", long.class), of("f", float.class), of("d", double.class),
        };
        String[] types = {"boolean", "byte", "char", "short", "int", "long", "float", "double"};

        // 1. a value of each primitive type goes as it is
        say("a value of each type",
                call(of("all", boolean.class, byte.class, char.class, short.class, int.class, long.class,
                        float.class, double.class, String.class),
                        null, true, (byte) -2, 'c', (short) -400, 500000, 6000000000L, 7.5f, 8.25, "t"));

        // 2. a box goes for its own type and for each wider one, and for no other
        Object[] boxes = {
            true, (byte) -5, 'a', (short) -300, 16777217, (1L << 53) + 1, 1.25f, 1e300,
        };
        for (Object box : boxes) {
            String name = box.getClass().getName();
            System.out.print(name.substring(name.lastIndexOf('.') + 1));
            System.out.print(" ");
            System.out.print(box);
            System.out.print(" goes for");
            for (int taker = 0; taker < takers.length; taker++) {
                String given = call(takers[taker], null, box);
                if (!given.startsWith("refused")) {
                    System.out.print(" ");
                    System.out.print(types[taker]);
                    System.out.print(" ");
                    System.out.print(given);
                }
            }
            System.out.println();
        }
        say("an Integer for a short, a Long for an int, a Double for a float",
                call(takers[3], null, 1), call(takers[4], null, 1L), call(takers[6], null, 1.0));
        say("a String for an int, an array for a long, nothing for a boolean",
                call(takers[4], null, "21"), call(takers[5], null, (Object) new long[] {1}),
                call(takers[0], null, (Object) null));

        // 3. a result of each primitive type comes in the box of its type
        say("results",
                boxOf(of("not", boolean.class), false), boxOf(of("nextByte", byte.class), (byte) 127),
                boxOf(of("nextChar", char.class), 'y'), boxOf(of("nextShort", short.class), (short) -1),
                boxOf(of("twice", int.class), 1 << 30), boxOf(of("squared", long.class), 3000000000L),
                boxOf(of("half", float.class), 5f), boxOf(of("third", double.class), 1.0));
        say("a result of a narrower argument",
                boxOf(of("squared", long.class), (short) -3), boxOf(of("third", double.class), 'c'),
                boxOf(of("half", float.class), 7L), boxOf(of("twice", int.class), (byte) -64));
        Method twice = of("twice", int.class);
        say("no result, a String, no String",
                boxOf(of("nothing", int.class), 1), boxOf(of("same", String.class), "text"),
                boxOf(of("same", String.class), null));
        say("the box of a small result is the one that its class keeps",
                String.valueOf(twice.invoke(null, 25) == twice.invoke(null, 25)),
                String.valueOf(twice.invoke(null, 25) == (Object) Integer.valueOf(50)));

        // 4. an object goes for its class, for a class above it and for an interface it has
        Shape shape = new Shape(3, 0L, "");
        Square square = new Square();
        say("for an Object", call(of("object", Object.class), null, "text"),
                call(of("object", Object.class), null, 5), call(of("object", Object.class), null, (Object) null));
        say("for a String", call(of("text", String.class), null, "text"),
                call(of("text", String.class), null, (Object) null), call(of("text", String.class), null, 5),
                call(of("text", String.class), null, new Object()));
        say("for a class", call(of("shape", Shape.class), null, shape), call(of("shape", Shape.class), null, square),
                call(of("shape", Shape.class), null, "shape"), call(of("shape", Shape.class), null, (Object) null));
        say("for an interface", call(of("named", Named.class), null, shape),
                call(of("named", Named.class), null, square), call(of("named", Named.class), null, "named"));
        say("for a Number", call(of("number", Number.class), null, 7), call(of("number", Number.class), null, 7.9),
                call(of("number", Number.class), null, 'c'));
        say("for an array of int", call(of("ints", int[].class), null, (Object) new int[3]),
                call(of("ints", int[].class), null, (Object) new long[3]),
                call(of("ints", int[].class), null, (Object) new Integer[3]), call(of("ints", int[].class), null, 3));
        say("for an array of objects", call(of("objects", Object[].class), null, (Object) new String[2]),
                call(of("objects", Object[].class), null, (Object) new int[2][2]),
                call(of("objects", Object[].class), null, (Object) new int[2]),
                call(of("objects", Object[].class), null, "objects"));
        say("for an array of arrays", call(of("texts", String[][].class), null, (Object) new String[4][1]),
                call(of("texts", String[][].class), null, (Object) new String[4]),
                call(of("texts", String[][].class), null, (Object) new Object[4][1]));

        // 5. as many arguments as the method has parameters
        say("too few and too many", call(twice, null), call(twice, null, 1, 2),
                call(of("none"), null, 1), call(twice, null, (Object[]) null));
        say("none, in an array and in no array", call(of("none"), null), call(of("none"), null, (Object[]) null));
        say("the count comes before the types", call(twice, null, "one", "two"));

        // 6. the object of a call is of the class of the method
        Method more = Shape.class.getDeclaredMethod("more", int.class);
        Method scaled = Shape.class.getDeclaredMethod("scaled", long.class, double.class);
        Method name = Named.class.getDeclaredMethod("name");
        say("on an object of the class and of a subclass", call(more, shape, 10), call(more, square, 10),
                call(more, square, (short) 10), call(scaled, square, 3, 1.5f), call(name, shape), call(name, square));
        say("on an object of another class", call(more, "shape", 10), call(name, "named"));
        say("on an array", call(more, new Shape[1], 10));
        say("on no object", call(more, null, 10));
        more.setAccessible(true);
        say("on no object, when the method is made accessible", call(more, null, 10));
        say("the object comes before the arguments", call(more, "shape"), call(more, "shape", "ten"));
        say("a static method takes any object", call(twice, shape, 4), call(twice, "any", 4));

        // 7. a constructor takes its arguments in the same way
        Constructor<?> three = Shape.class.getConstructor(int.class, long.class, String.class);
        Constructor<?> one = Shape.class.getConstructor(char.class);
        Constructor<?> five = Shape.class.getConstructor(double.class, float.class, short.class, byte.class,
                boolean.class);
        say("a constructor", make(three, 1, 2L, "xyz"), make(one, 'q'), make(five, 2.5, 1.5f, (short) 7, (byte) -1, true),
                make(Square.class.getConstructor()));
        say("with narrower arguments", make(three, (byte) 1, 'a', "xyz"), make(three, (short) -1, 2, ""),
                make(five, 2, 3L, (byte) 7, (byte) -1, false), make(five, 'a', 'b', (short) 0, (byte) 0, false));
        say("with arguments that do not go", make(three, 1L, 2L, "xyz"), make(three, 1, 2L, 3), make(one, 1),
                make(one, "q"), make(five, 2.5, 1.5, (short) 7, (byte) -1, true), make(one, (Object) null));
        say("with too few and too many", make(one), make(one, 'q', 'r'), make(Square.class.getConstructor(), 1),
                make(three, (Object[]) null));

        // 8. many calls, with arguments of narrower types in turn
        Method squared = of("squared", long.class);
        Method third = of("third", double.class);
        Object[] numbers = {(byte) 3, (short) 300, 'x', 70000, 5000000000L};
        long sum = 0;
        double thirds = 0;
        int refused = 0;
        for (int round = 0; round < 300; round++) {
            Object number = numbers[round % numbers.length];
            sum += (Long) squared.invoke(null, number) % 1000;
            thirds += (Double) third.invoke(null, number);
            sum += (Integer) more.invoke(round % 2 == 0 ? shape : square, round);
            if (call(twice, null, number).startsWith("refused")) {
                refused++;
            }
        }
        say("three hundred rounds", String.valueOf(sum), String.valueOf(thirds), String.valueOf(refused));
    }
}
