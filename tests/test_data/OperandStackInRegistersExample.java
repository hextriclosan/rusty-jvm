package samples.jit;

/**
 * Values that stay on the operand stack where the VM looks at a frame, for the just-in-time
 * compiler, which has the operand stack in registers inside a block: a conditional
 * expression in the middle of a sum, a {@code switch} in one, calls inside an expression
 * that allocate and collect, so that an object is only on the operand stack of the caller
 * through a collection, and instructions that throw with values below their operands.
 */
public class OperandStackInRegistersExample {
    static final class Box {
        final int value;
        final String name;

        Box(int value, String name) {
            this.value = value;
            this.name = name;
        }
    }

    static int collections;

    public static void main(String[] args) {
        System.out.println("conditionals: " + conditionals(400));
        System.out.println("longs and doubles: " + longsAndDoubles(400));
        System.out.println("a switch: " + switches(400));
        System.out.println("references: " + references(400));
        System.out.println("boxes through collections: " + throughCollections(120));
        System.out.println("thrown: " + thrown(200));
        System.out.println("collections asked for: " + collections);
    }

    // an `int` stays on the operand stack over the ends of the blocks of two conditionals
    static long conditionals(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum += i + (i % 3 == 0 ? i * 2 : i % 5 == 0 ? -i : 7) * (i % 2 == 0 ? 3 : 5);
        }
        return sum;
    }

    // values of two slots do, beside one of one slot
    static String longsAndDoubles(int count) {
        long whole = 0;
        double part = 0;
        for (int i = 0; i < count; i++) {
            whole += (long) i * 1_000_003L + (i % 4 == 0 ? 1L << 40 : i % 7 == 0 ? -5L : (long) i);
            part += i * 0.5 + (i % 3 == 0 ? 0.25 : i % 11 == 0 ? -1.5 : i / 8.0) + (float) i / 3;
        }
        return whole + " " + part;
    }

    // a value below the key of a `switch`, of each kind
    static long switches(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum += i * switch (i % 5) {
                case 0 -> 2;
                case 1 -> 3;
                case 2 -> i;
                default -> -1;
            };
            sum += i + switch (i * 1000 % 7000) {
                case 0 -> 11L;
                case 3000 -> 13L;
                case 6000 -> 17L;
                default -> 1L;
            };
        }
        return sum;
    }

    // a reference stays on the operand stack over the ends of blocks, and null among them
    static String references(int count) {
        StringBuilder text = new StringBuilder();
        Box even = new Box(2, "even");
        Box odd = new Box(1, "odd");
        int nulls = 0;
        for (int i = 0; i < count; i++) {
            Box box = i % 9 == 0 ? null : i % 2 == 0 ? even : odd;
            nulls += box == null ? 1 : 0;
            if (i % 40 == 0) {
                text.append(i).append(box == null ? "none" : box.name).append(i % 80 == 0 ? ',' : ';');
            }
        }
        return text + " " + nulls;
    }

    // The first box is only on the operand stack of this method while the second is made,
    // and while a collection runs.
    static long throughCollections(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum += combine(new Box(i, "a" + i), collect(i), new Box(i * 2, "b" + i));
            sum += new Box(i, "c").value + collect(i) + new Box(i, "d" + i).name.length();
        }
        return sum;
    }

    static int combine(Box first, int between, Box second) {
        return first.value + between + second.value + first.name.length() + second.name.length();
    }

    // makes garbage, and asks for a collection every tenth time
    static int collect(int i) {
        byte[][] garbage = new byte[4][];
        for (int j = 0; j < garbage.length; j++) {
            garbage[j] = new byte[256 + i];
        }
        if (i % 10 == 0) {
            System.gc();
            collections++;
        }
        return garbage[3].length;
    }

    // an instruction throws with values below its operands on the operand stack
    static String thrown(int count) {
        long sum = 0;
        String byZero = "";
        String noElement = "";
        String noObject = "";
        int[] numbers = new int[8];
        Box nothing = null;
        for (int i = 0; i < count; i++) {
            try {
                sum += i + 1000 / (i % 7) + (long) i * 3;
            } catch (ArithmeticException e) {
                sum -= 1;
                byZero = e.getMessage();
            }
            try {
                sum += i * 2 + numbers[i % 10] + i;
            } catch (ArrayIndexOutOfBoundsException e) {
                sum += 5;
                noElement = e.getMessage();
            }
            try {
                sum += i + (i % 50 == 49 ? nothing : new Box(i, "t")).value;
            } catch (NullPointerException e) {
                sum += 7;
                noObject = e.getMessage();
            }
        }
        return sum + " | " + byZero + " | " + noElement + " | " + noObject;
    }
}
