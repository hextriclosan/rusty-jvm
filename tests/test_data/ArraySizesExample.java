package samples.arrays.sizes;

import java.lang.reflect.Array;
import java.util.function.Supplier;

/**
 * Arrays of a length no array can have: less than none, which is a
 * NegativeArraySizeException that says the length, and more than the longest array there is,
 * which is an OutOfMemoryError whatever room the heap has.
 */
public class ArraySizesExample {
    static void attempt(String what, Supplier<Object> allocation) {
        try {
            Object array = allocation.get();
            int length = array instanceof int[] ints ? ints.length : ((Object[]) array).length;
            System.out.println(what + ": an array of " + length);
        } catch (NegativeArraySizeException | OutOfMemoryError e) {
            System.out.println(what + ": " + e);
        }
    }

    public static void main(String[] args) {
        int minusOne = args.length - 1;
        int longest = Integer.MAX_VALUE;

        attempt("new int[-1]", () -> new int[minusOne]);
        attempt("new long[-7]", () -> new long[minusOne - 6]);
        attempt("new String[-5]", () -> new String[minusOne - 4]);
        attempt("new int[-2][]", () -> new int[minusOne - 1][]);
        attempt("new int[3][-1]", () -> new int[3][minusOne]);
        attempt("new int[0][-2]", () -> new int[0][minusOne - 1]);
        attempt("new int[-3][-1][5]", () -> new int[minusOne - 2][minusOne][5]);
        attempt("Array.newInstance(int.class, -4)", () -> Array.newInstance(int.class, minusOne - 3));
        attempt("Array.newInstance(String.class, -9)", () -> Array.newInstance(String.class, minusOne - 8));

        attempt("new byte[Integer.MAX_VALUE]", () -> new byte[longest]);
        attempt("new long[Integer.MAX_VALUE - 1]", () -> new long[longest - 1]);
        attempt("new Object[Integer.MAX_VALUE]", () -> new Object[longest]);
        attempt("new int[Integer.MAX_VALUE][2]", () -> new int[longest][2]);
        attempt("new int[2][Integer.MAX_VALUE]", () -> new int[2][longest]);
        attempt("Array.newInstance(char.class, Integer.MAX_VALUE)", () -> Array.newInstance(char.class, longest));

        // an array without elements has no arrays below it, however long they were to be
        attempt("new int[0][Integer.MAX_VALUE]", () -> new int[0][longest]);
        attempt("new int[2][0][Integer.MAX_VALUE]", () -> new int[2][0][longest]);
        attempt("new int[0]", () -> new int[minusOne + 1]);
        attempt("Array.newInstance(int.class, 0)", () -> Array.newInstance(int.class, minusOne + 1));
    }
}
