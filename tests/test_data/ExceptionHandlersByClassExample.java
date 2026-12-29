package samples.exceptions.handlersbyclass;

import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.UncheckedIOException;
import java.util.ArrayList;
import java.util.List;
import java.util.NoSuchElementException;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Which handler an exception goes to is asked of the class of the exception, for each
 * {@code catch} of a method. The answer is the same each time, for as many classes of exceptions
 * as come, for exceptions that the program throws, that the VM throws and that come out of
 * methods of the JDK, and from many threads at once. A handler can be anywhere in a method,
 * also more than 32,767 bytes of code from its start.
 */
public class ExceptionHandlersByClassExample {

    static class Base extends Exception {
        Base(String message) { super(message); }
    }
    static class Mid extends Base {
        Mid(String message) { super(message); }
    }
    static class Leaf extends Mid {
        Leaf(String message) { super(message); }
    }
    static class Other extends Exception {
        Other(String message) { super(message); }
    }
    static class Unchecked extends RuntimeException {
        Unchecked(String message) { super(message); }
    }
    static class Failure extends Error {
        Failure(String message) { super(message); }
    }

    /** The exceptions that are thrown, by their number. */
    static Throwable thrown(int number) {
        switch (number) {
            case 0: return new Base("base");
            case 1: return new Mid("mid");
            case 2: return new Leaf("leaf");
            case 3: return new Other("other");
            case 4: return new Unchecked("unchecked");
            case 5: return new Failure("failure");
            case 6: return new IllegalStateException("state");
            case 7: return new IllegalArgumentException("argument");
            case 8: return new NumberFormatException("format");
            case 9: return new FileNotFoundException("file");
            case 10: return new UncheckedIOException(new IOException("io"));
            case 11: return new NoSuchElementException("element");
            case 12: return new ArithmeticException("arithmetic");
            case 13: return new Throwable("throwable");
            case 14: return new Exception("exception");
            default: return new Error("error");
        }
    }

    static final int KINDS = 16;

    static void raise(int number) throws Throwable {
        throw thrown(number);
    }

    /** Many handlers for one try: the first that is of the class of the exception takes it. */
    static String byManyHandlers(int number) {
        try {
            raise(number);
            return "nothing";
        } catch (Leaf caught) {
            return "Leaf";
        } catch (Mid caught) {
            return "Mid";
        } catch (Base caught) {
            return "Base";
        } catch (NumberFormatException caught) {
            return "NumberFormatException";
        } catch (IllegalArgumentException | IllegalStateException caught) {
            return "IllegalArgument|IllegalState";
        } catch (IOException caught) {
            return "IOException";
        } catch (RuntimeException caught) {
            return "RuntimeException";
        } catch (Error caught) {
            return "Error";
        } catch (Exception caught) {
            return "Exception";
        } catch (Throwable caught) {
            return "Throwable";
        }
    }

    /** One class of exceptions, and a handler that depends on where it is thrown. */
    static String byThePlace(int place) {
        StringBuilder path = new StringBuilder();
        try {
            try {
                path.append('a');
                if (place == 0) {
                    throw new Mid("inner");
                }
                path.append('b');
            } catch (Leaf notThis) {
                path.append("Leaf");
            } finally {
                path.append('f');
            }
            path.append('c');
            if (place == 1) {
                throw new Mid("outer");
            }
            path.append('d');
        } catch (Mid caught) {
            path.append("Mid(").append(caught.getMessage()).append(')');
        } finally {
            path.append('F');
        }
        try {
            if (place == 2) {
                throw new Mid("last");
            }
            path.append('e');
        } catch (Base caught) {
            path.append("Base(").append(caught.getMessage()).append(')');
        }
        return path.toString();
    }

    static int depth(int levels, int number) throws Throwable {
        if (levels == 0) {
            throw thrown(number);
        }
        try {
            return depth(levels - 1, number) + 1;
        } catch (Other passed) {
            // not for the others: they go on to the method that called
            throw new Unchecked("from " + passed.getMessage() + " at " + levels);
        } finally {
            passedBy.incrementAndGet();
        }
    }

    static final AtomicInteger passedBy = new AtomicInteger();

    /** Exceptions that the VM throws, and that come out of methods of the JDK. */
    static String ofTheVm(int kind) {
        Object nothing = null;
        int[] ints = new int[2];
        Object text = "text";
        Object[] texts = new String[1];
        int zero = ints[0];
        try {
            switch (kind) {
                case 0: return "" + nothing.hashCode();
                case 1: return "" + ints[2];
                case 2: return "" + (Integer) text;
                case 3: texts[0] = 1; return "stored";
                case 4: return "" + 7 / zero;
                case 5: return "" + new int[zero - 1].length;
                case 6: return "" + Integer.parseInt("seven");
                case 7: return "" + List.of(1).get(3);
                case 8: return "" + new ArrayList<String>().iterator().next();
                case 9: return "" + "text".substring(9);
                case 10: return "" + Class.forName("no.such.Class");
                case 11: return "" + (7L % (long) zero);
                default: return "nothing";
            }
        } catch (ArrayIndexOutOfBoundsException caught) {
            return "ArrayIndexOutOfBounds: " + caught.getMessage();
        } catch (StringIndexOutOfBoundsException caught) {
            return "StringIndexOutOfBounds";
        } catch (IndexOutOfBoundsException caught) {
            return "IndexOutOfBounds";
        } catch (NullPointerException | ClassCastException | ArrayStoreException caught) {
            return caught.getClass().getSimpleName();
        } catch (NumberFormatException caught) {
            return "NumberFormat";
        } catch (ArithmeticException | NegativeArraySizeException caught) {
            return caught.getClass().getSimpleName() + ": " + caught.getMessage();
        } catch (ReflectiveOperationException caught) {
            return "ReflectiveOperation: " + caught.getClass().getSimpleName();
        } catch (RuntimeException caught) {
            return "RuntimeException: " + caught.getClass().getSimpleName();
        }
    }

    /**
     * A method of more than 32,767 bytes of code: each {@code finally} is in the code once for
     * each way to it, so eleven of them, one in the other, are 2,048 copies of the last. The
     * try after them, and its handlers, are behind all of that.
     */
    static int far(int what) {
        int x = 0;
        int zero = 0;
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
        try { x++; } finally {
            x = x * 31 + what;
        } } } } } } } } } } }
        try {
            if (what == 1) {
                throw new IllegalStateException("far");
            }
            if (what == 2) {
                x += 10 / zero;
            }
            if (what == 3) {
                throw new Unchecked("far");
            }
            x += 5;
        } catch (IllegalStateException caught) {
            x += 100;
        } catch (ArithmeticException caught) {
            x += 200;
        } catch (RuntimeException caught) {
            x += 300;
        } finally {
            x += 1_000;
        }
        return x;
    }

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    public static void main(String[] args) throws Exception {
        // 1. many handlers for one try, exceptions of sixteen classes
        StringBuilder first = new StringBuilder();
        for (int number = 0; number < KINDS; number++) {
            first.append(thrown(number).getClass().getSimpleName()).append(" to ").append(byManyHandlers(number))
                    .append(number == KINDS - 1 ? "" : ", ");
        }
        say("the handler of each", first);
        int same = 0;
        for (int round = 0; round < 20; round++) {
            StringBuilder again = new StringBuilder();
            // the other way round, so that an exception of each class comes first to a handler some time
            for (int number = KINDS - 1; number >= 0; number--) {
                again.insert(0, thrown(number).getClass().getSimpleName() + " to " + byManyHandlers(number)
                        + (number == KINDS - 1 ? "" : ", "));
            }
            if (again.toString().equals(first.toString())) {
                same++;
            }
        }
        say("the same in each of 20 rounds", same == 20);

        // 2. one class of exceptions, thrown at three places of a method
        say("by the place", byThePlace(0) + " | " + byThePlace(1) + " | " + byThePlace(2) + " | " + byThePlace(3));

        // 3. through the frames of a recursion, with a handler in each that takes one class only
        StringBuilder through = new StringBuilder();
        for (int number : new int[] {2, 3, 4, 5, 13}) {
            passedBy.set(0);
            try {
                depth(6, number);
                through.append("nothing");
            } catch (Unchecked caught) {
                through.append("Unchecked(").append(caught.getMessage()).append(')');
            } catch (Exception caught) {
                through.append(caught.getClass().getSimpleName());
            } catch (Throwable caught) {
                through.append("a Throwable: ").append(caught.getClass().getSimpleName());
            }
            through.append(" by ").append(passedBy.get()).append(number == 13 ? "" : ", ");
        }
        say("through six frames", through);

        // 4. what the VM throws, and what comes out of methods of the JDK
        for (int kind = 0; kind <= 12; kind++) {
            say("of the VM, " + kind, ofTheVm(kind));
        }
        int again = 0;
        for (int round = 0; round < 10; round++) {
            for (int kind = 0; kind <= 12; kind++) {
                if (!ofTheVm(kind).isEmpty()) {
                    again++;
                }
            }
        }
        say("and ten rounds more", again);

        // 5. handlers that are far in the code of their method
        say("far", far(0) + " " + far(1) + " " + far(2) + " " + far(3) + " " + far(4));

        // 6. four threads at once, in methods no thread has thrown in yet
        AtomicInteger right = new AtomicInteger();
        Thread[] threads = new Thread[4];
        for (int index = 0; index < threads.length; index++) {
            threads[index] = new Thread(() -> {
                for (int round = 0; round < 10; round++) {
                    for (int number = 0; number < KINDS; number++) {
                        String expected;
                        Throwable thrown = thrown(number);
                        if (thrown instanceof Error) {
                            expected = "an error";
                        } else if (thrown instanceof Mid) {
                            expected = "a mid";
                        } else if (thrown instanceof RuntimeException) {
                            expected = "unchecked";
                        } else if (thrown instanceof Exception) {
                            expected = "checked";
                        } else {
                            expected = "the rest";
                        }
                        if (inAThread(number).equals(expected)) {
                            right.incrementAndGet();
                        }
                    }
                }
            });
            threads[index].start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        say("right handlers in four threads", right.get());
    }

    static String inAThread(int number) {
        try {
            raise(number);
            return "nothing";
        } catch (Mid caught) {
            return "a mid";
        } catch (RuntimeException caught) {
            return "unchecked";
        } catch (Exception caught) {
            return "checked";
        } catch (Error caught) {
            return "an error";
        } catch (Throwable caught) {
            return "the rest";
        }
    }
}
