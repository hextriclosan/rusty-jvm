package samples.jit;

import java.util.ArrayList;
import java.util.List;

/**
 * {@code instanceof} and {@code checkcast}, for the function that the code of the just-in-time
 * compiler calls for them: objects of the class itself, of a class below it, of a class that
 * has an interface from a class above, of arrays, of more classes than one instruction keeps
 * at hand, and null; and a cast that fails, whose message tells the two classes. Each method
 * is called three times: the second and the third time with objects of classes that the
 * instruction did not meet before.
 */
public class CastsByAFunctionExample {
    interface Shape {
        int corners();
    }

    static class Circle implements Shape {
        public int corners() {
            return 0;
        }
    }

    static class Square implements Shape {
        public int corners() {
            return 4;
        }
    }

    static class Cube extends Square {
        public int corners() {
            return 8;
        }
    }

    static class Stone {
    }

    public static void main(String[] args) {
        Object[][] rounds = {
            {new Circle(), new Square(), "text", null},
            {new Cube(), new Stone(), new int[2], new Shape[1], new Circle()},
            {Integer.valueOf(7), new ArrayList<String>(), new Square[0], new Object(), new Cube(), null},
        };
        for (Object[] objects : rounds) {
            System.out.println("instances: " + instances(objects));
            System.out.println("corners of the shapes: " + corners(objects));
            System.out.println("casts: " + casts(objects));
        }
        System.out.println("a sum in a loop: " + sum(new Object[] {new Cube(), new Circle(), "none", new Square()}, 1000));
    }

    static String instances(Object[] objects) {
        StringBuilder told = new StringBuilder();
        for (Object object : objects) {
            told.append(object instanceof Shape ? 'S' : '-');
            told.append(object instanceof Square ? 'Q' : '-');
            told.append(object instanceof Cube ? 'C' : '-');
            told.append(object instanceof Object[] ? 'A' : '-');
            told.append(object instanceof Shape[] ? 'H' : '-');
            told.append(object instanceof List ? 'L' : '-');
            told.append(object instanceof Comparable ? 'O' : '-');
            told.append(' ');
        }
        return told.toString();
    }

    static int corners(Object[] objects) {
        int corners = 0;
        for (Object object : objects) {
            if (object instanceof Shape) {
                Shape shape = (Shape) object;
                corners += shape.corners();
            }
        }
        return corners;
    }

    static String casts(Object[] objects) {
        StringBuilder told = new StringBuilder();
        for (Object object : objects) {
            try {
                Square square = (Square) object;
                told.append(square == null ? "null" : "a square of " + square.corners()).append("; ");
            } catch (ClassCastException e) {
                told.append(e.getMessage()).append("; ");
            }
        }
        return told.toString();
    }

    static long sum(Object[] objects, int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            Object object = objects[i % objects.length];
            if (object instanceof Shape) {
                sum += ((Shape) object).corners();
            }
            if (object instanceof String) {
                sum += ((String) object).length();
            }
        }
        return sum;
    }
}
