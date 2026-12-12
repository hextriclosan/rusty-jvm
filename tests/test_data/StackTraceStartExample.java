package samples.exceptions.proper.handling.of.fillinstacktrace;

/**
 * Where a stack trace starts: past the frames filling it in, those of fillInStackTrace and of
 * the throwable's own constructors, and nothing more; whatever else of the throwable's class is
 * on the stack is part of it, and so are the frames of whatever else the throwable makes.
 */
public class StackTraceStartExample {
    static class Created extends RuntimeException {
        static Created create() {
            return new Created();
        }
    }

    static class Refilling extends RuntimeException {
        @Override
        public synchronized Throwable fillInStackTrace() {
            return super.fillInStackTrace();
        }
    }

    static class Chained extends Created {
        Chained() {
            this(1);
        }

        Chained(int unused) {
        }
    }

    static class Outer extends RuntimeException {
        final RuntimeException inner = new RuntimeException();
    }

    static void print(String label, Throwable throwable) {
        StackTraceElement[] trace = throwable.getStackTrace();
        System.out.println(label + ": " + trace[0].getMethodName() + ":" + trace[0].getLineNumber()
                + ", then " + trace[1].getMethodName() + ":" + trace[1].getLineNumber());
    }

    static Throwable refilling() {
        return new Refilling();
    }

    static Throwable chained() {
        return new Chained();
    }

    static Throwable inner() {
        return new Outer().inner;
    }

    public static void main(String[] args) {
        print("made by a method of its own class", Created.create());
        print("with fillInStackTrace overridden", refilling());
        print("through chained constructors", chained());
        print("made by another's constructor", inner());
    }
}
