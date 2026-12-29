package samples.jit;

/**
 * Constants, locals and the operand stack, for the machine code that the just-in-time compiler
 * makes of their instructions: the constants that an instruction has in itself, the loads and
 * the stores of a local of each type, and the instructions that move what is on the operand
 * stack. Each method has instructions of these groups and little else, and the values it
 * returns tell that every one of them did what it does interpreted.
 */
public class ConstantsLocalsAndStackExample {
    private int number;
    private long wide;
    private static int calls;

    public static void main(String[] args) {
        System.out.println("constants: " + constants());
        System.out.println("constants of a push: " + pushed());
        System.out.println("constants of two slots: " + twoSlots());
        System.out.println("loads and stores: " + moved(3, 1L << 40, 2.5f, -0.125, "an object"));
        System.out.println("many locals: " + manyLocals(1, 2, 3, 4, 5L, 6L, 7.0, 8.0f, "nine"));
        System.out.println("a value stored twice: " + storedTwice());
        ConstantsLocalsAndStackExample example = new ConstantsLocalsAndStackExample();
        System.out.println("a value stored and used: " + example.storedAndUsed() + " " + example.number + " "
                + example.wide);
        System.out.println("an element stored and used: " + elementStoredAndUsed());
        System.out.println("results that nobody takes: " + dropped() + " after " + calls + " calls");
        System.out.println("a null: " + aNull());
    }

    static int constants() {
        int minusOne = -1;
        int zero = 0;
        int one = 1;
        int two = 2;
        int three = 3;
        int four = 4;
        int five = 5;
        float nothing = 0.0f;
        float single = 1.0f;
        float twice = 2.0f;
        return minusOne + zero + one + two + three + four + five + (int) (nothing + single + twice);
    }

    static int pushed() {
        int least = -128;
        int most = 127;
        int leastOfTwoBytes = -32768;
        int mostOfTwoBytes = 32767;
        int hundred = 100;
        int thousand = 1000;
        return least + most + leastOfTwoBytes + mostOfTwoBytes + hundred + thousand;
    }

    static String twoSlots() {
        long zero = 0L;
        long one = 1L;
        double nothing = 0.0;
        double single = 1.0;
        return zero + " " + one + " " + nothing + " " + single;
    }

    static String moved(int i, long l, float f, double d, Object o) {
        int i2 = i;
        long l2 = l;
        float f2 = f;
        double d2 = d;
        Object o2 = o;
        i = 0;
        l = 0;
        f = 0;
        d = 0;
        o = null;
        return i2 + " " + l2 + " " + f2 + " " + d2 + " " + o2 + ", not " + i + " " + l + " " + f + " " + d + " " + o;
    }

    static String manyLocals(int a, int b, int c, int d, long e, long f, double g, float h, String i) {
        // each goes to a local past the first four, and comes back
        int a2 = d;
        int b2 = c;
        int c2 = b;
        int d2 = a;
        long e2 = f;
        long f2 = e;
        double g2 = g;
        float h2 = h;
        String i2 = i;
        return a2 + " " + b2 + " " + c2 + " " + d2 + " " + e2 + " " + f2 + " " + g2 + " " + h2 + " " + i2;
    }

    static String storedTwice() {
        int a;
        int b;
        long c;
        long d;
        a = b = 7;
        c = d = 1L;
        return a + " " + b + " " + c + " " + d;
    }

    String storedAndUsed() {
        int taken = (number = 5);
        long takenWide = (wide = 1L);
        return taken + " " + takenWide;
    }

    static String elementStoredAndUsed() {
        int[] numbers = new int[2];
        long[] wides = new long[2];
        int taken = (numbers[1] = 4);
        long takenWide = (wides[1] = 1L);
        return taken + " " + takenWide + " " + numbers[1] + " " + wides[1];
    }

    static int counted() {
        return ++calls;
    }

    static long countedWide() {
        return ++calls;
    }

    static int dropped() {
        counted();
        countedWide();
        counted();
        return calls;
    }

    static String aNull() {
        Object nothing = null;
        Object again = nothing;
        return "" + again;
    }
}
