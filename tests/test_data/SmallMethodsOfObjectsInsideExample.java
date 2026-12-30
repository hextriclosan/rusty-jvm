package samples.jit;

/**
 * Small methods that are called on an object, for the just-in-time compiler, which has the
 * method of a class inside the code of its caller where the call has met objects of one
 * class or of two: a call by an interface and a call by a class, on objects of one class,
 * of two, and of three, a class that the call meets only when its code is made, methods
 * that read and write a field of their object and return a value of each kind, a call on
 * null, and a method that throws.
 */
public class SmallMethodsOfObjectsInsideExample {
    interface Shape {
        int corners();

        long area(int side);

        int sides();

        int late();
    }

    static final class Square implements Shape {
        public int corners() {
            return 4;
        }

        public long area(int side) {
            return (long) side * side;
        }

        public int sides() {
            return 4;
        }

        public int late() {
            return 40;
        }
    }

    static final class Line implements Shape {
        public int corners() {
            return 2;
        }

        public long area(int side) {
            return side;
        }

        public int sides() {
            return 1;
        }

        public int late() {
            return 10;
        }
    }

    static final class Dot implements Shape {
        public int corners() {
            return 0;
        }

        public long area(int side) {
            return 0;
        }

        public int sides() {
            return 0;
        }

        public int late() {
            return 1;
        }
    }

    static class Counter {
        int count;
        long sum;
        String label = "a counter";

        int count() {
            return count;
        }

        void add(int by) {
            count += by;
        }

        void keep(long more) {
            sum = sum * 31 + more;
        }

        double half() {
            return count * 0.5;
        }

        float third() {
            return count / 3f;
        }

        String label() {
            return label;
        }

        int at(int[] numbers) {
            return numbers[count & 15];
        }
    }

    public static void main(String[] args) {
        Shape[] shapes = {new Square(), new Line(), new Dot()};
        System.out.println("one class: " + ofOneClass(shapes, 3000));
        System.out.println("two classes: " + ofTwoClasses(shapes, 3000));
        System.out.println("three classes: " + ofThreeClasses(shapes, 3000));
        System.out.println("a class that comes late: " + ofAClassThatComesLate(shapes, 3000));
        System.out.println("fields: " + fields(new Counter(), 3000));
        System.out.println("thrown: " + thrown(shapes, new Counter(), 400));
    }

    // the call meets squares only
    static long ofOneClass(Shape[] shapes, int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum += shapes[0].corners() + i;
        }
        return sum;
    }

    // The call has met a square and a line when the loop starts, and meets them by turns.
    static long ofTwoClasses(Shape[] shapes, int count) {
        long sum = shapes[0].area(1) + shapes[1].area(1);
        for (int i = 0; i < count; i++) {
            sum += shapes[i & 1].area(i & 15);
        }
        return sum;
    }

    // three classes are more than a call has at hand: each call is made
    static long ofThreeClasses(Shape[] shapes, int count) {
        long sum = shapes[0].sides() + shapes[1].sides() + shapes[2].sides();
        for (int i = 0; i < count; i++) {
            sum += shapes[i % 3].sides() * i;
        }
        return sum;
    }

    // the call meets squares for long, and then lines and dots, when it has its code
    static long ofAClassThatComesLate(Shape[] shapes, int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            Shape shape = i < count / 2 ? shapes[0] : shapes[1 + (i & 1)];
            sum += shape.late();
        }
        return sum;
    }

    // Methods of a class that read and write the fields of their object, and return a value
    // of each kind: an int, a double, a float, a reference, and nothing.
    static String fields(Counter counter, int count) {
        long sum = 0;
        double halves = 0;
        float thirds = 0;
        String label = null;
        for (int i = 0; i < count; i++) {
            counter.add(i & 3);
            counter.keep(i);
            sum += counter.count();
            halves += counter.half();
            thirds += counter.third();
            label = counter.label();
        }
        return sum + " " + counter.count + " " + counter.sum + " " + halves + " " + thirds
                + " " + label;
    }

    // A call on null, and a small method that throws, once each, when the loop has run long:
    // the first has no frame of the method in its stack trace, and the second has.
    static String thrown(Shape[] shapes, Counter counter, int count) {
        long sum = 0;
        String onNull = "";
        String noElement = "";
        int[] numbers = new int[8];
        for (int i = 0; i < count; i++) {
            try {
                sum += (i == 250 ? null : shapes[0]).corners();
            } catch (NullPointerException e) {
                onNull = e.getMessage() + " in " + where(e);
            }
            counter.count = i == 251 ? 9 : i & 7;
            try {
                sum += counter.at(numbers);
            } catch (ArrayIndexOutOfBoundsException e) {
                noElement = e.getMessage() + " in " + where(e);
            }
        }
        return sum + " | " + onNull + " | " + noElement;
    }

    // the two frames on top of where it was thrown
    static String where(Throwable thrown) {
        StackTraceElement[] trace = thrown.getStackTrace();
        return trace[0].getMethodName() + ":" + trace[0].getLineNumber()
                + " from " + trace[1].getMethodName() + ":" + trace[1].getLineNumber();
    }
}
