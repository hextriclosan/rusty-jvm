package samples.jit;

/**
 * Code that is compiled and code that is not, in one run. With the threshold that the
 * just-in-time compiler has unless an option says, 5,000, two methods here get hot and one does
 * not:
 *
 * <pre>
 *             calls   loop rounds    count
 *  hotLoop        1        25,000   25,001   hot by the rounds of its loop, in the middle of it
 *  often     26,425             0   26,425   hot by its calls
 *  seldom       500         1,425    1,925   not hot: it stays interpreted
 * </pre>
 *
 * The code and the interpreter hand over to each other at every call and return between the
 * three, at the head of the loop that gets hot, and at the handlers: of an exception that the
 * interpreted method throws and the compiled loop catches, and of one that the compiled method
 * throws and the interpreted one catches.
 */
public class InterpretedAndCompiledExample {
    private static int caughtByTheLoop;
    private static int caughtBySeldom;

    public static void main(String[] args) {
        System.out.println("a loop that gets hot: " + hotLoop(25000));
        System.out.println("caught by the loop: " + caughtByTheLoop);
        System.out.println("caught by the method that is called seldom: " + caughtBySeldom);
    }

    static long hotLoop(int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum += often(i);
            if (i % 50 == 0) {
                try {
                    sum += seldom(i);
                } catch (IllegalStateException e) {
                    caughtByTheLoop++;
                    sum -= e.getMessage().length();
                }
            }
        }
        return sum;
    }

    static int often(int i) {
        if (i < 0) {
            throw new IllegalArgumentException("negative: " + i);
        }
        return i % 7 + 1;
    }

    static int seldom(int i) {
        if (i % 1000 == 0) {
            throw new IllegalStateException("round " + i);
        }
        int result = 0;
        for (int round = 0; round < 3; round++) {
            try {
                // the one in the middle is negative
                result += often(round == 1 ? -i : i + round);
            } catch (IllegalArgumentException e) {
                caughtBySeldom++;
                result += e.getMessage().length();
            }
        }
        return result;
    }
}
