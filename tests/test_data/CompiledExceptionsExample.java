package samples.jit;

/**
 * Exceptions, for the code that the just-in-time compiler makes of a method. An exception that
 * a frame catches by itself leaves the frame in its code, at the handler. One that another
 * frame catches makes the code leave, and the interpreter loop enters the code of the frame
 * that catches it, at its handler. The messages and the lines of the stack traces are those of
 * the interpreter.
 */
public class CompiledExceptionsExample {
    private static int finallyRuns;

    public static void main(String[] args) {
        System.out.println("caught where it is thrown: " + caughtHere(4) + " " + caughtHere(0));
        System.out.println("caught two frames up: " + twoFramesUp(1) + " " + twoFramesUp(-1));
        System.out.println("through a finally: " + throughFinally(-1) + ", which ran " + finallyRuns);
        System.out.println("thrown by the VM: " + ofTheVm(0) + ", " + ofTheVm(1) + ", " + ofTheVm(2));
        System.out.println("thrown again: " + thrownAgain());
        System.out.println("in a loop: " + inALoop(300));
        System.out.println("the frames of a trace:");
        for (String frame : trace()) {
            System.out.println("  " + frame);
        }
        System.out.println("recursion with no end: " + noEnd());
    }

    static String caughtHere(int divisor) {
        try {
            return "quotient " + 100 / divisor;
        } catch (ArithmeticException e) {
            return "caught " + e.getMessage();
        }
    }

    static String twoFramesUp(int value) {
        try {
            return "passed " + middle(value);
        } catch (IllegalArgumentException e) {
            return "caught " + e.getMessage();
        }
    }

    static int middle(int value) {
        // a frame between the throw and the catch, with a value on its operand stack
        return 10 + bottom(value);
    }

    static int bottom(int value) {
        if (value < 0) {
            throw new IllegalArgumentException("below zero: " + value);
        }
        return value;
    }

    static String throughFinally(int value) {
        try {
            return "passed " + withFinally(value);
        } catch (IllegalArgumentException e) {
            return "caught " + e.getMessage();
        }
    }

    static int withFinally(int value) {
        try {
            return withFinallyBelow(value) + middle(value);
        } finally {
            finallyRuns++;
        }
    }

    static int withFinallyBelow(int value) {
        try {
            return bottom(value);
        } finally {
            finallyRuns++;
        }
    }

    static String ofTheVm(int which) {
        int[] three = new int[3];
        Object text = "text";
        try {
            switch (which) {
                case 0:
                    return "element " + three[which + 5];
                case 1:
                    return "length " + lengthOf(null);
                default:
                    return "number " + (Integer) text;
            }
        } catch (ArrayIndexOutOfBoundsException e) {
            return e.getMessage();
        } catch (NullPointerException e) {
            return "a NullPointerException";
        } catch (ClassCastException e) {
            return "a ClassCastException";
        }
    }

    static int lengthOf(String text) {
        return text.length();
    }

    static String thrownAgain() {
        try {
            try {
                bottom(-7);
                return "passed";
            } catch (IllegalArgumentException e) {
                throw new IllegalStateException("again", e);
            }
        } catch (IllegalStateException e) {
            return e.getMessage() + ", because of " + e.getCause().getMessage();
        }
    }

    static int inALoop(int rounds) {
        int caught = 0;
        for (int i = 0; i < rounds; i++) {
            try {
                bottom(i % 3 - 1);
            } catch (IllegalArgumentException e) {
                caught++;
            }
        }
        return caught;
    }

    static String[] trace() {
        try {
            middle(-3);
            return new String[0];
        } catch (IllegalArgumentException e) {
            StackTraceElement[] elements = e.getStackTrace();
            String[] frames = new String[elements.length];
            for (int i = 0; i < elements.length; i++) {
                frames[i] = elements[i].getMethodName() + " at line " + elements[i].getLineNumber();
            }
            return frames;
        }
    }

    static String noEnd() {
        try {
            return "ended at " + deeper(0);
        } catch (StackOverflowError e) {
            return "a StackOverflowError";
        }
    }

    static int deeper(int depth) {
        return deeper(depth + 1) + 1;
    }
}
