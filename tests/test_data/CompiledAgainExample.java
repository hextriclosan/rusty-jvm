package samples.jit;

/**
 * A method whose code is made before the interpreter has found what its instructions name,
 * for the just-in-time compiler, which compiles such a method again when its code has waited
 * long, by the size of the method: the loop of {@code late} runs three rounds of arithmetic,
 * in which it gets its code with a low threshold, and only then gets to its fields, its
 * static field, its {@code new}, its cast and its calls, for some thousands of rounds. The loop of {@code lateFields} gets to fields only, and calls
 * nothing: its frame has no other way out of the code that was made first. A method that
 * waits for what is never found is there as well: it names a class that is never used.
 */
public class CompiledAgainExample {
    interface Shape {
        int corners();
    }

    static class Square implements Shape {
        final int side;
        long area;

        Square(int side) {
            this.side = side;
        }

        public int corners() {
            return 4;
        }

        private long twice() {
            return side * 2L;
        }
    }

    static class Circle {
        int radius;
        long area;

        Circle(int radius) {
            this.radius = radius;
        }
    }

    static class NeverUsed {
        static int touch() {
            return 1;
        }
    }

    static int rounds;
    static long total;

    public static void main(String[] args) {
        System.out.println("late: " + late(4000));
        System.out.println("late once more: " + late(50));
        Circle circle = new Circle(5);
        System.out.println("late fields: " + lateFields(circle, 3500));
        System.out.println("the circle: " + circle.radius + " " + circle.area);
        System.out.println("never: " + never(5000));
        System.out.println("the rounds: " + rounds + ", the total: " + total);
    }

    static long late(int count) {
        long sum = 0;
        Object kept = null;
        for (int i = 0; i < count; i++) {
            if (i < 3) {
                // the first rounds: nothing that a constant names
                sum += i * 7;
                continue;
            }
            // from the fourth round on: all that the interpreter has to find
            Square square = new Square(i);
            square.area = (long) square.side * square.side;
            kept = square;
            Shape shape = (Shape) kept;
            rounds++;
            sum += square.area + shape.corners() + square.twice() + twice(i);
            if (kept instanceof Square) {
                sum++;
            }
        }
        return sum;
    }

    static int twice(int number) {
        return number * 2;
    }

    // the fields of a circle and the static field are named by this method alone
    static long lateFields(Circle circle, int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            if (i < 3) {
                sum += i;
                continue;
            }
            circle.area += (long) circle.radius * i;
            total += circle.area;
            sum += total % 1000;
        }
        return sum;
    }

    // its code waits for a class that no round of it gets to
    static long never(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            if (i < 0) {
                sum += NeverUsed.touch();
            }
            sum += i;
        }
        return sum;
    }
}
