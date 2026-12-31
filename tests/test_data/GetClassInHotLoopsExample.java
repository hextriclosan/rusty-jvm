package samples.jit;

import java.util.EnumMap;
import java.util.concurrent.TimeUnit;

/** `getClass` of objects of many kinds in loops, in a small method, on null, and as `EnumMap` asks. */
public class GetClassInHotLoopsExample {
    static class Point {
        final int x;

        Point(int x) {
            this.x = x;
        }

        /** Small enough to be inside its caller. */
        @Override
        public boolean equals(Object other) {
            return other != null && other.getClass() == getClass() && ((Point) other).x == x;
        }

        @Override
        public int hashCode() {
            return x;
        }
    }

    static class Below extends Point {
        Below(int x) {
            super(x);
        }
    }

    enum Kind {
        ONE,
        TWO {
            @Override
            int more() {
                return 2;
            }
        };

        int more() {
            return 1;
        }
    }

    static int of(Object object, Class<?>[] classes) {
        Class<?> its = object.getClass();
        for (int i = 0; i < classes.length; i++) {
            if (classes[i] == its) {
                return i;
            }
        }
        return -1;
    }

    static String name(Object object) {
        try {
            return object.getClass().getSimpleName();
        } catch (NullPointerException e) {
            return "null in " + e.getStackTrace()[0].getMethodName();
        }
    }

    public static void main(String[] args) {
        Runnable lambda = () -> { };
        Object[] objects = {new Point(1), new Below(1), new int[1], new Object[1], new Point[1], "text",
            Kind.ONE, Kind.TWO, Point.class, new Object(), lambda, 5, new int[1][1]};
        Class<?>[] classes = {Point.class, Below.class, int[].class, Object[].class, Point[].class,
            String.class, Kind.class, Kind.TWO.getClass(), Class.class, Object.class, lambda.getClass(),
            Integer.class, int[][].class};
        long sum = 0;
        for (int round = 0; round < 6_000; round++) {
            sum = sum * 7 + of(objects[round % objects.length], classes);
        }
        System.out.println("classes: " + sum);

        int equal = 0;
        Point[] points = {new Point(1), new Point(2), new Below(1), new Below(2), null};
        for (int round = 0; round < 6_000; round++) {
            equal += points[round % 4].equals(points[round * 3 % 5]) ? 1 : 0;
        }
        System.out.println("equal: " + equal);

        EnumMap<Kind, Integer> kinds = new EnumMap<>(Kind.class);
        EnumMap<TimeUnit, Integer> units = new EnumMap<>(TimeUnit.class);
        kinds.put(Kind.TWO, 3);
        units.put(TimeUnit.DAYS, 4);
        sum = 0;
        for (int round = 0; round < 6_000; round++) {
            Kind kind = (round & 1) == 0 ? Kind.ONE : Kind.TWO;
            Integer value = kinds.get(kind);
            sum += (value == null ? kind.more() : value) + units.getOrDefault(TimeUnit.DAYS, 0);
            sum += kinds.containsKey(objects[round % objects.length]) ? 1 : 0;
        }
        System.out.println("enum maps: " + sum);

        String names = "";
        for (int round = 0; round < 60; round++) {
            names = name(objects[round % 7]) + " " + name(null) + " " + name(points[2]);
        }
        System.out.println("names: " + names);
    }
}
