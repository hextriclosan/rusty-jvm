package samples.jit;

import java.util.function.IntBinaryOperator;
import java.util.function.IntUnaryOperator;

/**
 * Small methods that call small methods, for the just-in-time compiler, which has them inside
 * one another in the code of the caller: static methods, a constructor with the constructors
 * of its superclasses, a lambda with the method of its body, a chain of calls that is deeper
 * than the code takes, and methods three calls deep that throw.
 */
public class SmallMethodsInsideOneAnotherExample {
    static int twice(int x) {
        return x * 2;
    }

    static int twiceAndOne(int x) {
        return twice(x) + 1;
    }

    static long scaled(int x, long by) {
        return twiceAndOne(x) * by;
    }

    static class Base {
        int id;

        Base(int id) {
            this.id = id;
        }
    }

    static class Named extends Base {
        Named(int id) {
            super(id);
        }

        int idTwice() {
            return twice(id);
        }
    }

    static final class Empty {
    }

    static int one(int x) {
        return x + 1;
    }

    static int two(int x) {
        return one(x) + 1;
    }

    static int three(int x) {
        return two(x) + 1;
    }

    static int four(int x) {
        return three(x) + 1;
    }

    static int five(int x) {
        return four(x) + 1;
    }

    static int six(int x) {
        return five(x) + 1;
    }

    static int divided(int a, int b) {
        return a / b;
    }

    static int dividedAndOne(int a, int b) {
        return divided(a, b) + 1;
    }

    static int dividedTwice(int a, int b) {
        return dividedAndOne(a, b) * 2;
    }

    static int idOf(Base base) {
        return base.id;
    }

    static int idOfAndOne(Base base) {
        return idOf(base) + 1;
    }

    static int idOfTwice(Base base) {
        return idOfAndOne(base) * 2;
    }

    public static void main(String[] args) {
        System.out.println("statics: " + statics(3000));
        System.out.println("constructors: " + constructors(3000));
        System.out.println("lambdas: " + lambdas(3000));
        System.out.println("deep: " + deep(3000));
        System.out.println("thrown: " + thrown(400));
    }

    // a method that calls a method that calls a method, with a `long` and an `int`
    static long statics(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum += scaled(i, 3L) - i;
        }
        return sum;
    }

    // A constructor has that of its superclass inside, which has that of `Object`, and writes
    // its field last. The constructor of a class with no field has that of `Object` alone.
    static String constructors(int count) {
        long sum = 0;
        Object last = null;
        for (int i = 0; i < count; i++) {
            Named named = new Named(i);
            sum += named.idTwice() + named.id;
            last = new Empty();
        }
        return sum + " " + last.getClass().getSimpleName();
    }

    // The method of the class of a lambda calls the method with the body of the lambda: one
    // that takes nothing from around it, one of two arguments, one that takes a value from
    // around it, and a reference to a method.
    static long lambdas(int count) {
        int around = 7;
        IntUnaryOperator addsOne = x -> x + 1;
        IntBinaryOperator times = (a, b) -> a * b;
        IntUnaryOperator addsWhatIsAround = x -> x + around;
        IntBinaryOperator sums = Integer::sum;
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum += addsOne.applyAsInt(i) + times.applyAsInt(i, 3) + addsWhatIsAround.applyAsInt(i)
                    + sums.applyAsInt(i, 11);
        }
        return sum;
    }

    // six methods, each of which calls the next: more than the code has inside one another
    static long deep(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            sum += six(i);
        }
        return sum;
    }

    // A division by zero and a read of a field of null, each three calls deep and thrown
    // once, when the loop has run long: each has the frames of the three methods.
    static String thrown(int count) {
        long sum = 0;
        String byZero = "";
        String ofNull = "";
        Base base = new Base(5);
        for (int i = 0; i < count; i++) {
            try {
                sum += dividedTwice(i, i == 250 ? 0 : 3);
            } catch (ArithmeticException e) {
                byZero = e.getMessage() + " in " + where(e);
            }
            try {
                sum += idOfTwice(i == 251 ? null : base);
            } catch (NullPointerException e) {
                ofNull = e.getMessage() + " in " + where(e);
            }
        }
        return sum + " | " + byZero + " | " + ofNull;
    }

    // the four frames on top of where it was thrown
    static String where(Throwable thrown) {
        StackTraceElement[] trace = thrown.getStackTrace();
        StringBuilder where = new StringBuilder();
        for (int i = 0; i < 4; i++) {
            where.append(i == 0 ? "" : " from ")
                    .append(trace[i].getMethodName())
                    .append(':')
                    .append(trace[i].getLineNumber());
        }
        return where.toString();
    }
}
