package samples.reflection.methodhandle.fields;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Fields that are read and written through method handles, and the records that do so. */
public class FieldHandlesExample {
    static class Base {
        byte tiny = -7;
        long first = 1L << 40;
        String name = "base";
        volatile int count = 5;
    }

    static class Below extends Base {
        boolean flag = true;
        char letter = '￾';
        short small = Short.MIN_VALUE;
        float ratio = -0.5f;
        double wide = Math.PI;
        String name = "below";
        int[] numbers = {1, 2};
    }

    static class Statics {
        static {
            System.out.println("Statics is initialized");
        }

        static String text = "text";
        static long number = -2L;
        static byte tiny = 3;
    }

    static class BelowStatics extends Statics {
    }

    record Point(int x, int y) {
    }

    record Mixed(String name, long id, double ratio, byte tiny, boolean flag, char letter, Point at, int[] numbers) {
    }

    record Nothing() {
    }

    public static void main(String[] args) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        read(lookup);
        write(lookup);
        statics(lookup);
        noObject(lookup);
        records();
    }

    private static void read(MethodHandles.Lookup lookup) throws Throwable {
        Below below = new Below();
        MethodHandle first = lookup.findGetter(Base.class, "first", long.class);
        MethodHandle nameOfBase = lookup.findGetter(Base.class, "name", String.class);
        MethodHandle nameOfBelow = lookup.findGetter(Below.class, "name", String.class);
        // an object of a class below has the fields of the class above, and its own of the name
        System.out.println((long) first.invokeExact((Base) below) + " "
                + (String) nameOfBase.invokeExact((Base) below) + " "
                + (String) nameOfBelow.invokeExact(below) + " "
                + (String) nameOfBase.invokeExact(new Base()));
        System.out.println(lookup.findGetter(Below.class, "tiny", byte.class).invoke(below) + " "
                + lookup.findGetter(Below.class, "count", int.class).invoke(below) + " "
                + lookup.findGetter(Below.class, "flag", boolean.class).invoke(below) + " "
                + (int) (char) lookup.findGetter(Below.class, "letter", char.class).invoke(below) + " "
                + lookup.findGetter(Below.class, "small", short.class).invoke(below) + " "
                + lookup.findGetter(Below.class, "ratio", float.class).invoke(below) + " "
                + lookup.findGetter(Below.class, "wide", double.class).invoke(below));
        int[] numbers = (int[]) lookup.findGetter(Below.class, "numbers", int[].class).invokeExact(below);
        System.out.println(numbers.length + " " + (numbers == below.numbers));
    }

    private static void write(MethodHandles.Lookup lookup) throws Throwable {
        Below below = new Below();
        lookup.findSetter(Base.class, "first", long.class).invokeExact((Base) below, Long.MIN_VALUE + 1);
        lookup.findSetter(Base.class, "name", String.class).invokeExact((Base) below, "written");
        lookup.findSetter(Below.class, "tiny", byte.class).invoke(below, Byte.MIN_VALUE);
        lookup.findSetter(Below.class, "count", int.class).invoke(below, -1);
        lookup.findSetter(Below.class, "flag", boolean.class).invoke(below, false);
        lookup.findSetter(Below.class, "letter", char.class).invoke(below, 'z');
        lookup.findSetter(Below.class, "ratio", float.class).invoke(below, 7);
        lookup.findSetter(Below.class, "wide", double.class).invoke(below, 1e300);
        lookup.findSetter(Below.class, "numbers", int[].class).invoke(below, (Object) null);
        System.out.println(below.first + " " + ((Base) below).name + " " + below.name + " " + below.tiny + " "
                + below.count + " " + below.flag + " " + below.letter + " " + below.small + " " + below.ratio
                + " " + below.wide + " " + below.numbers);
    }

    private static void statics(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle text = lookup.findStaticGetter(BelowStatics.class, "text", String.class);
        MethodHandle number = lookup.findStaticSetter(Statics.class, "number", long.class);
        System.out.println("before the first access");
        System.out.println((String) text.invokeExact());
        number.invokeExact(1L << 33);
        lookup.findStaticSetter(Statics.class, "tiny", byte.class).invokeExact((byte) -3);
        System.out.println(Statics.number + " " + Statics.tiny + " "
                + (long) lookup.findStaticGetter(Statics.class, "number", long.class).invokeExact());
    }

    private static void noObject(MethodHandles.Lookup lookup) throws Throwable {
        MethodHandle first = lookup.findGetter(Base.class, "first", long.class);
        try {
            System.out.println((long) first.invokeExact((Base) null));
        } catch (NullPointerException e) {
            System.out.println("no object to read of");
        }
        try {
            lookup.findSetter(Base.class, "name", String.class).invokeExact((Base) null, "lost");
        } catch (NullPointerException e) {
            System.out.println("no object to write to");
        }
        MethodHandle filtered = MethodHandles.filterReturnValue(first,
                lookup.findStatic(Long.class, "toHexString", MethodType.methodType(String.class, long.class)));
        System.out.println((String) filtered.invokeExact(new Base()));
    }

    /** The methods of a record go over its fields by handles. */
    private static void records() {
        int[] numbers = {4};
        Mixed one = new Mixed("one", -1L, 0.0, (byte) -1, true, 'a', new Point(1, 2), null);
        Mixed same = new Mixed("one", -1L, 0.0, (byte) -1, true, 'a', new Point(1, 2), null);
        Mixed other = new Mixed("one", -1L, -0.0, (byte) -1, true, 'a', new Point(1, 2), null);
        System.out.println(one + " " + new Nothing());
        System.out.println(one.equals(same) + " " + one.equals(other) + " " + one.equals(null) + " "
                + (one.hashCode() == same.hashCode()) + " " + new Nothing().equals(new Nothing()));
        System.out.println(new Mixed(null, 0, Double.NaN, (byte) 0, false, 'b', null, numbers)
                .equals(new Mixed(null, 0, Double.NaN, (byte) 0, false, 'b', null, numbers)));
        Map<Point, List<String>> byPoint = new HashMap<>();
        for (int i = 0; i < 2000; i++) {
            byPoint.put(new Point(i % 50, i % 3), List.of("point", String.valueOf(i)));
        }
        System.out.println(byPoint.size() + " " + byPoint.get(new Point(49, 2)) + " " + new Point(3, 4).hashCode());
    }
}
