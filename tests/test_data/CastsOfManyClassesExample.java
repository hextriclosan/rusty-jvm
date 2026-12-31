package samples.jit;

import java.io.IOException;
import java.io.InputStream;
import java.lang.invoke.MethodHandles;

/**
 * Casts and `instanceof` of objects of one class, of some, of arrays, and of more classes than the
 * answers for compiled code have places.
 */
public class CastsOfManyClassesExample {
    interface Marked {
        int mark();
    }

    static class Plain {
        int value = 5;
    }

    static class Below extends Plain implements Marked {
        @Override
        public int mark() {
            return value + 1;
        }
    }

    static class Other implements Marked {
        @Override
        public int mark() {
            return 9;
        }
    }

    /** Defined many times over, as a class of its own each time. */
    static class OneOfMany implements Marked {
        @Override
        public int mark() {
            return 3;
        }
    }

    static int kinds(Object object) {
        int kinds = object instanceof Plain ? 1 : 0;
        kinds += object instanceof Marked ? 2 : 0;
        kinds += object instanceof Object[] ? 4 : 0;
        kinds += object instanceof int[] ? 8 : 0;
        kinds += object instanceof Comparable<?> ? 16 : 0;
        kinds += object instanceof Marked[] ? 32 : 0;
        return kinds;
    }

    static int value(Object object) {
        return ((Plain) object).value;
    }

    static int mark(Object object) {
        return object == null ? 0 : ((Marked) object).mark();
    }

    /** What is cast is asked again right after, and null can be cast. */
    static int length(Object object) {
        Object[] array = (Object[]) object;
        return array == null ? -1 : array.length;
    }

    static String wrong(Object object) {
        try {
            return "no: " + value(object);
        } catch (ClassCastException e) {
            return e.getStackTrace()[0].getMethodName();
        }
    }

    private static Object[] many() throws IOException, ReflectiveOperationException {
        byte[] bytes;
        try (InputStream in = CastsOfManyClassesExample.class
                .getResourceAsStream("CastsOfManyClassesExample$OneOfMany.class")) {
            bytes = in.readAllBytes();
        }
        Object[] many = new Object[200];
        for (int i = 0; i < many.length; i++) {
            Class<?> defined = MethodHandles.lookup().defineHiddenClass(bytes, true).lookupClass();
            many[i] = i % 5 == 4 ? new Below() : defined.getDeclaredConstructor().newInstance();
        }
        return many;
    }

    public static void main(String[] args) throws Exception {
        Object[] objects = {new Plain(), new Below(), new Other(), new Object[2], new int[3],
            "text", null, new Marked[4], new Integer[5], new int[6][7], new Object()};
        long sum = 0;
        for (int round = 0; round < 6_000; round++) {
            for (Object object : objects) {
                sum = sum * 3 + kinds(object);
            }
        }
        System.out.println("kinds: " + sum);

        sum = 0;
        for (int round = 0; round < 6_000; round++) {
            sum += value(objects[round & 1]) + mark(objects[1 + (round & 1)]) + mark(null);
            sum = sum * 3 + length(objects[new int[] {3, 6, 7, 8, 9}[round % 5]]);
        }
        System.out.println("casts: " + sum);

        Object[] many = many();
        sum = 0;
        for (int round = 0; round < 60; round++) {
            for (Object object : many) {
                sum = sum * 3 + mark(object) + kinds(object);
            }
        }
        System.out.println("many: " + sum);

        String wrong = "";
        for (int round = 0; round < 40; round++) {
            wrong = wrong(objects[2]) + " " + wrong(objects[4]) + " " + wrong(objects[1]);
        }
        System.out.println("wrong: " + wrong);
        try {
            value(objects[2]);
        } catch (ClassCastException e) {
            System.out.println(e.getMessage());
        }
    }
}
