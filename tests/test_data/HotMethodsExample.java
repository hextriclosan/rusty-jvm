package samples.jit;

/**
 * Methods that get hot in different ways, and one that does not. The just-in-time compiler
 * counts the calls of a method and the rounds of its loops, and a method is hot when the count
 * gets to the threshold, which is 5,000 unless an option says.
 *
 * <pre>
 *                      calls   loop rounds    count
 *  calledOften         7,500             0    7,500   hot by its calls
 *  withALongLoop           1        25,000   25,001   hot by its loop rounds
 *  calledAndLooping    2,000         4,000    6,000   hot by both: neither is enough alone
 *  calledSeldom           10           100      110   not hot
 *  main                    1         9,510    9,511   hot by the rounds of its own loops
 * </pre>
 */
public class HotMethodsExample {
    public static void main(String[] args) {
        int often = 0;
        for (int i = 0; i < 7500; i++) {
            often += calledOften(i);
        }
        System.out.println("called often: " + often);

        System.out.println("with a long loop: " + withALongLoop(25000));

        long both = 0;
        for (int i = 0; i < 2000; i++) {
            both += calledAndLooping(i);
        }
        System.out.println("called and looping: " + both);

        int seldom = 0;
        for (int i = 0; i < 10; i++) {
            seldom += calledSeldom(i);
        }
        System.out.println("called seldom: " + seldom);
    }

    // With its branch it is called wherever it is used: a method of one run of instructions
    // would be inside the code of `main` once that is compiled, and no call of it counted.
    private static int calledOften(int i) {
        return i < 0 ? 0 : i % 7 + 1;
    }

    private static long withALongLoop(int rounds) {
        long sum = 0;
        for (int i = 0; i < rounds; i++) {
            sum += (long) i * i;
        }
        return sum;
    }

    private static long calledAndLooping(int i) {
        long product = 1;
        for (int round = 0; round < 2; round++) {
            product *= i + round;
        }
        return product;
    }

    private static int calledSeldom(int i) {
        int sum = 0;
        for (int round = 0; round < 10; round++) {
            sum += i ^ round;
        }
        return sum;
    }
}
