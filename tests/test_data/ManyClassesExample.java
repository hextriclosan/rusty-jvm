package samples.classes.many;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.reflect.Array;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;

/**
 * Many classes at once: more than a thousand of them, most of them classes of arrays, each
 * asked for by its objects and by its mirror, again and again. A class is the same class
 * whenever it is asked for, however many classes came after it.
 */
public class ManyClassesExample {

    interface Shape { }
    static class Circle implements Shape { }
    static class Ball extends Circle { }
    record Point(int x, int y) { }
    enum Color { RED, GREEN }

    static final Class<?>[] ELEMENTS = {
            int.class, long.class, String.class, Object.class, Shape.class, Ball.class, Point.class, Color.class,
    };
    static final int DIMENSIONS = 100;

    static int doubled(int value) {
        return value * 2;
    }

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    public static void main(String[] args) throws Throwable {
        // 1. a class of arrays for each of eight types of elements and each number of dimensions
        List<Object> arrays = new ArrayList<>();
        Map<Class<?>, Integer> numbers = new IdentityHashMap<>();
        Class<?>[] components = ELEMENTS.clone();
        for (int dimensions = 1; dimensions <= DIMENSIONS; dimensions++) {
            for (int element = 0; element < ELEMENTS.length; element++) {
                // an array of one dimension more than the last one of this type of elements
                Object array = Array.newInstance(components[element], 1);
                components[element] = array.getClass();
                numbers.put(array.getClass(), arrays.size());
                arrays.add(array);
            }
        }
        say("classes of arrays", numbers.size());

        // 2. each object tells its class, and the class tells what it is, whatever came after it
        int right = 0;
        long lengthOfNames = 0;
        for (int round = 0; round < 3; round++) {
            for (int number = 0; number < arrays.size(); number++) {
                Object array = arrays.get(number);
                Class<?> type = array.getClass();
                int dimensions = number / ELEMENTS.length + 1;
                Class<?> element = ELEMENTS[number % ELEMENTS.length];

                Class<?> component = type;
                for (int level = 0; level < dimensions; level++) {
                    component = component.getComponentType();
                }
                boolean isRight = numbers.get(type) == number
                        && type.isArray()
                        && type.isInstance(array)
                        && component == element
                        && type.getName().lastIndexOf('[') == dimensions - 1
                        && type.getSuperclass() == Object.class
                        && Array.newInstance(type.getComponentType(), 0).getClass() == type
                        && (dimensions == 1 || type.getComponentType().isInstance(arrays.get(number
                                - ELEMENTS.length)));
                if (isRight) {
                    right++;
                }
                lengthOfNames += type.getName().length();
            }
        }
        say("right in three rounds", right + " of " + 3 * arrays.size() + ", " + lengthOfNames);
        say("the first and the last", arrays.get(0).getClass().getName() + " "
                + arrays.get(2).getClass().getSimpleName() + " "
                + arrays.get(arrays.size() - 1).getClass().getName().length() + " "
                + arrays.get(arrays.size() - 4).getClass().getComponentType().getName().substring(98));

        // 3. the classes that were there before all of these are what they were
        Object[] objects = {new Circle(), new Ball(), new Point(1, 2), Color.GREEN, "text", 7, new int[0], Shape.class};
        StringBuilder told = new StringBuilder();
        for (Object object : objects) {
            Class<?> type = object.getClass();
            told.append(type.getSimpleName()).append('<').append(type.getSuperclass().getSimpleName()).append(' ');
        }
        say("older classes", told.toString().trim());
        say("instances", Shape.class.isInstance(objects[1]) + " " + Circle.class.isInstance(objects[1]) + " "
                + Ball.class.isInstance(objects[0]) + " " + Record.class.isInstance(objects[2]) + " "
                + Enum.class.isInstance(objects[3]) + " " + Shape[].class.isInstance(new Ball[0]) + " "
                + Object[].class.isInstance(objects[6]));

        // 4. a class that is loaded after them, and a method of it called through a handle
        class Late {
            int tripled(int value) {
                return value * 3;
            }
        }
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle doubled = lookup.findStatic(ManyClassesExample.class, "doubled",
                MethodType.methodType(int.class, int.class));
        MethodHandle tripled = lookup.findVirtual(Late.class, "tripled", MethodType.methodType(int.class, int.class));
        Late late = new Late();
        int sum = 0;
        for (int round = 0; round < 200; round++) {
            sum += (int) doubled.invokeExact(round) + (int) tripled.invokeExact(late, round);
        }
        say("a class that came late", Late.class.getName().substring(21) + " " + late.getClass().getSuperclass().getSimpleName()
                + " " + sum);
    }
}
