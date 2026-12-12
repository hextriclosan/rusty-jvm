package samples.javacore.stackoverflow;

/**
 * Prints how deep two runaway recursions get before their StackOverflowError, one through frames
 * with no locals and one through frames with forty: what the size of the stack decides. That is
 * -Xss's, or, given a size as the argument, the size a new thread asks for, which they run on.
 */
public class StackSizeExample {
    private static int depth;

    static void recurse() {
        depth++;
        recurse();
    }

    static void recurseWithLocals() {
        depth++;
        long a0 = 0, a1 = 0, a2 = 0, a3 = 0, a4 = 0, a5 = 0, a6 = 0, a7 = 0, a8 = 0, a9 = 0;
        long b0 = 0, b1 = 0, b2 = 0, b3 = 0, b4 = 0, b5 = 0, b6 = 0, b7 = 0, b8 = 0, b9 = 0;
        recurseWithLocals();
    }

    static int depthOf(Runnable recursion) {
        depth = 0;
        try {
            recursion.run();
        } catch (StackOverflowError e) {
            // as deep as it gets
        }
        return depth;
    }

    public static void main(String[] args) throws InterruptedException {
        Runnable measure = () -> System.out.println(
                depthOf(StackSizeExample::recurse) + " " + depthOf(StackSizeExample::recurseWithLocals));
        if (args.length == 0) {
            measure.run();
        } else {
            Thread sized = new Thread(null, measure, "sized", Long.parseLong(args[0]));
            sized.start();
            sized.join();
        }
    }
}
