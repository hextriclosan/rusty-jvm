package samples.jit;

/**
 * Methods whose code has each of the shapes that the just-in-time compiler cuts into blocks:
 * straight code, a branch, an expression with two ways, loops, a switch of each kind, calls,
 * exception handlers, a monitor, a method that does nothing and one that returns what its last
 * call gave. The compiler finds the blocks of each, the instructions where the interpreter can
 * enter its code, and the depth of the operand stack on every way.
 */
public class BlocksExample {
    private static int counter;

    public static void main(String[] args) {
        System.out.println("straight: " + straight(3, 4));
        System.out.println("a branch: " + branch(5) + " " + branch(-5));
        System.out.println("an expression with two ways: " + twoWays(1, 7) + " " + twoWays(0, 7));
        System.out.println("a loop: " + loop(10));
        System.out.println("a loop in a loop: " + loopInLoop(4));
        System.out.println("a loop with its test at the end: " + testAtTheEnd(3));
        System.out.println("a table switch: " + tableSwitch(1) + tableSwitch(2) + tableSwitch(3) + tableSwitch(9));
        System.out.println("a lookup switch: " + lookupSwitch(10) + lookupSwitch(1000) + lookupSwitch(5));
        System.out.println("calls: " + calls(2));
        System.out.println("a handler: " + handler(0) + " " + handler(2));
        System.out.println("two handlers and a finally: " + finallyBlock(0) + " " + finallyBlock(1) + " " + counter);
        System.out.println("a monitor: " + monitor(new Object(), 6));
        System.out.println("longs and doubles: " + wide(3, 2.5));
        System.out.println("an array of arrays: " + arrays(3));
        System.out.println("a call that is handed on: " + handsOn(4));
    }

    static int straight(int a, int b) {
        return a * b + a;
    }

    static int branch(int x) {
        if (x < 0) {
            x = -x;
        }
        return x;
    }

    // the two ways meet with a value on the operand stack
    static int twoWays(int which, int x) {
        return x + (which == 1 ? x * 2 : x * 3);
    }

    static long loop(int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum += i;
        }
        return sum;
    }

    static int loopInLoop(int size) {
        int cells = 0;
        for (int row = 0; row < size; row++) {
            for (int column = 0; column <= row; column++) {
                cells++;
            }
        }
        return cells;
    }

    static int testAtTheEnd(int rounds) {
        int done = 0;
        do {
            done++;
        } while (done < rounds);
        return done;
    }

    static String tableSwitch(int key) {
        switch (key) {
            case 1:
                return "one ";
            case 2:
                return "two ";
            case 3:
                return "three ";
            default:
                return "many";
        }
    }

    static String lookupSwitch(int key) {
        switch (key) {
            case 10:
                return "ten ";
            case 1000:
                return "thousand ";
            default:
                return "other";
        }
    }

    // each call is a place where the interpreter comes back to the code
    static int calls(int x) {
        int doubled = straight(x, 1);
        int more = branch(doubled) + straight(doubled, doubled);
        return Math.max(more, loopInLoop(x));
    }

    static String handler(int divisor) {
        try {
            return "quotient " + 10 / divisor;
        } catch (ArithmeticException e) {
            return "caught";
        }
    }

    static String finallyBlock(int index) {
        int[] one = new int[1];
        try {
            one[index] = 1;
            return "stored";
        } catch (ArrayIndexOutOfBoundsException e) {
            return "out of bounds";
        } catch (RuntimeException e) {
            return "another";
        } finally {
            counter++;
        }
    }

    static int monitor(Object lock, int x) {
        synchronized (lock) {
            return x / 2;
        }
    }

    // values of two slots on the operand stack
    static double wide(long a, double b) {
        long shifted = a << 2;
        double product = shifted * b;
        return product > 10 ? product + a : product - a;
    }

    // nothing to enter: its code would only leave
    static void nothing() {
    }

    // after its last call the method only returns: the interpreter does not come back to the code
    static int handsOn(int x) {
        nothing();
        return straight(x, 2);
    }

    static int arrays(int size) {
        int[][] grid = new int[size][size];
        long[] longs = new long[size];
        for (int i = 0; i < size; i++) {
            grid[i][i] = i;
            longs[i] = grid[i][i] + 1L;
        }
        return grid.length + (int) longs[size - 1];
    }
}
