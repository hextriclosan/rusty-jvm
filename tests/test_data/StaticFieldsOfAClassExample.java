package samples.jit;

/**
 * Static fields, read and written, for the machine code that the just-in-time compiler makes of
 * a field that the interpreter keeps: a field of each type with its least and largest numbers,
 * a volatile one, fields of other classes and of a class above. The initializers of the other
 * classes write a line: each class is initialized at the moment at which it is when the program
 * is interpreted, and once. Each method is called three times.
 */
public class StaticFieldsOfAClassExample {
    static boolean flag;
    static byte small;
    static char letter;
    static short medium;
    static int number;
    static float single;
    static long wide;
    static double twice;
    static String text;
    static int[] numbers;
    static volatile long seen;

    static class Counter {
        static int count;
        static long total;

        static {
            System.out.println("Counter is initialized");
            count = 100;
        }
    }

    static class Late {
        static int value = told("Late is initialized", 7);
    }

    static class Above {
        static int shared = told("Above is initialized", 1);
    }

    static class Below extends Above {
        static int own = told("Below is initialized", 2);
    }

    static int told(String line, int value) {
        System.out.println(line);
        return value;
    }

    public static void main(String[] args) {
        for (int round = 1; round <= 3; round++) {
            write(round);
            System.out.println("round " + round + ": " + read());
            writeTheEnds(round == 1);
            System.out.println("the ends: " + readNumbers());
            System.out.println("of another class: " + count(round));
            System.out.println("a sum in a loop: " + sum(1000));
            System.out.println("a class that is used late: " + late(round));
            System.out.println("a field of the class above: " + inherited(round));
        }
    }

    static void write(int round) {
        flag = round == 1;
        small = (byte) (round - 3);
        letter = (char) ('a' + round);
        medium = (short) (round * -1000);
        number = round * 100_000;
        single = round * 1.5f;
        wide = round * 10_000_000_000L;
        twice = round / 3.0;
        text = "text " + round;
        numbers = new int[round];
        seen = -round;
    }

    static String read() {
        return flag + " " + small + " " + letter + " " + medium + " " + number + " " + single + " " + wide + " "
                + twice + " " + text + " " + numbers.length + " " + seen;
    }

    static void writeTheEnds(boolean least) {
        small = least ? Byte.MIN_VALUE : Byte.MAX_VALUE;
        letter = least ? Character.MIN_VALUE : Character.MAX_VALUE;
        medium = least ? Short.MIN_VALUE : Short.MAX_VALUE;
        number = least ? Integer.MIN_VALUE : Integer.MAX_VALUE;
        single = least ? Float.MIN_VALUE : Float.NaN;
        wide = least ? Long.MIN_VALUE : Long.MAX_VALUE;
        twice = least ? -0.0 : Double.NEGATIVE_INFINITY;
    }

    static String readNumbers() {
        return small + " " + (int) letter + " " + medium + " " + number + " " + Float.floatToIntBits(single) + " "
                + wide + " " + Double.doubleToLongBits(twice);
    }

    // the class of the counter is initialized at the first call, before its field is read
    static long count(int round) {
        Counter.count += round;
        Counter.total += Counter.count * 3_000_000_000L;
        return Counter.total + Counter.count;
    }

    static long sum(int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            number = i;
            wide += number;
            sum += wide + seen;
        }
        return sum;
    }

    // the class is initialized at the third call, when the method has its code
    static int late(int round) {
        if (round < 3) {
            return -1;
        }
        return Late.value + round;
    }

    // a read of a field that the class above declares initializes that class alone
    static int inherited(int round) {
        int shared = Below.shared;
        if (round >= 2) {
            shared += Below.own;
        }
        return shared;
    }
}
