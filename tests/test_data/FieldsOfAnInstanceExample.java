package samples.jit;

/**
 * Fields of an instance, read and written, for the function that the code of the just-in-time
 * compiler calls for a field that the interpreter has found: a field of each type, with the
 * least and the largest numbers, fields that a class above declares, a field of another object,
 * and a read and a write through a reference that is null. Each method is called twice with
 * the same code on its way: at the second call the interpreter has found its fields.
 */
public class FieldsOfAnInstanceExample {
    static class Base {
        int inherited;
        long inheritedWide;
    }

    static class Values extends Base {
        boolean flag;
        byte small;
        char letter;
        short medium;
        int number;
        float single;
        long wide;
        double twice;
        String text;
        Values next;
        int[] numbers;
    }

    public static void main(String[] args) {
        for (int round = 1; round <= 2; round++) {
            Values values = new Values();
            write(values, round);
            System.out.println("round " + round + ": " + read(values));
            writeTheEnds(values, round == 1);
            System.out.println("the ends: " + readNumbers(values));
            values.next = new Values();
            System.out.println("a field of another object: " + ofTheNext(values, round));
            System.out.println("a sum of fields in a loop: " + sum(values, 1000));
            System.out.println("read of null: " + readOfNull(null) + ", " + readOfNull(values));
            System.out.println("write to null: " + writeToNull(null) + ", " + writeToNull(values));
        }
    }

    static void write(Values values, int round) {
        values.flag = round == 1;
        values.small = (byte) (round - 3);
        values.letter = (char) ('a' + round);
        values.medium = (short) (round * -1000);
        values.number = round * 100_000;
        values.single = round * 1.5f;
        values.wide = round * 10_000_000_000L;
        values.twice = round / 3.0;
        values.text = "text " + round;
        values.numbers = new int[round];
        values.inherited = -round;
        values.inheritedWide = -round * 5_000_000_000L;
    }

    static String read(Values values) {
        return values.flag + " " + values.small + " " + values.letter + " " + values.medium + " " + values.number + " "
                + values.single + " " + values.wide + " " + values.twice + " " + values.text + " "
                + values.numbers.length + " " + values.inherited + " " + values.inheritedWide + " " + values.next;
    }

    static void writeTheEnds(Values values, boolean least) {
        values.small = least ? Byte.MIN_VALUE : Byte.MAX_VALUE;
        values.letter = least ? Character.MIN_VALUE : Character.MAX_VALUE;
        values.medium = least ? Short.MIN_VALUE : Short.MAX_VALUE;
        values.number = least ? Integer.MIN_VALUE : Integer.MAX_VALUE;
        values.single = least ? Float.MIN_VALUE : Float.NaN;
        values.wide = least ? Long.MIN_VALUE : Long.MAX_VALUE;
        values.twice = least ? -0.0 : Double.NEGATIVE_INFINITY;
    }

    static String readNumbers(Values values) {
        return values.small + " " + (int) values.letter + " " + values.medium + " " + values.number + " "
                + Float.floatToIntBits(values.single) + " " + values.wide + " "
                + Double.doubleToLongBits(values.twice);
    }

    static long ofTheNext(Values values, int round) {
        values.next.wide = values.wide - round;
        values.next.number = values.number / 2;
        values.next.next = values;
        return values.next.wide + values.next.number + values.next.next.next.inherited;
    }

    static long sum(Values values, int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            values.number = i;
            values.wide += values.number;
            sum += values.wide + values.inherited;
        }
        return sum;
    }

    static String readOfNull(Values values) {
        try {
            return "read " + values.number;
        } catch (NullPointerException e) {
            return e.getMessage();
        }
    }

    static String writeToNull(Values values) {
        try {
            values.wide = 7;
            return "written";
        } catch (NullPointerException e) {
            return e.getMessage();
        }
    }
}
