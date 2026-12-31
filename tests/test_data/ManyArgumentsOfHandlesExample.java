package samples.reflection.methodhandle.manyarguments;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.util.function.Supplier;

/** Call sites and method handles with few arguments and with many, narrow and wide. */
public class ManyArgumentsOfHandlesExample {
    interface Seven {
        String of(Object a, long b, double c, Object d, int e, byte f, Object g);
    }

    static class Made {
        final String told;

        Made(String a, long b, String c, double d, Object e, int f, String g) {
            told = a + b + c + d + e + f + g;
        }

        Made() {
            told = "nothing";
        }
    }

    public static void main(String[] args) throws Throwable {
        for (int round = 0; round < 300; round++) {
            String told = lambdas(round) + "\n" + constructors(round) + "\n" + bound(round);
            if (round % 299 == 0) {
                System.out.println(told);
            }
        }
    }

    /** What a lambda captures is given to its call site: nothing, one value, twelve slots. */
    private static String lambdas(int round) {
        String text = new String("text" + round);
        long wide = (1L << 40) + round;
        double ratio = round + 0.5;
        Object object = new int[] {round};
        char letter = 'z';
        Supplier<String> none = () -> "none";
        Supplier<String> one = () -> text;
        Supplier<String> many = () -> text + wide + ratio + ((int[]) object)[0] + letter + text.length();
        Seven seven = (a, b, c, d, e, f, g) -> a + "," + b + "," + c + "," + d + "," + e + "," + f + "," + g + wide;
        Supplier<Object> constructor = Made::new;
        return none.get() + " " + one.get() + " " + many.get() + " "
                + seven.of("a" + round, -1L, 0.25, text, round, (byte) -2, one.get()) + " "
                + ((Made) constructor.get()).told;
    }

    private static String constructors(int round) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle many = lookup.findConstructor(Made.class, MethodType.methodType(void.class,
                String.class, long.class, String.class, double.class, Object.class, int.class, String.class));
        MethodHandle none = lookup.findConstructor(Made.class, MethodType.methodType(void.class));
        Made made = (Made) many.invokeExact("a" + round, 1L << 35, "c" + round, -0.5, (Object) "e", round, "g" + round);
        return made.told + " " + ((Made) none.invokeExact()).told;
    }

    private static String bound(int round) throws Throwable {
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        MethodHandle joined = lookup.findStatic(ManyArgumentsOfHandlesExample.class, "joined",
                MethodType.methodType(String.class, String.class, long.class, long.class, long.class, String.class, int.class));
        MethodHandle ofTwo = MethodHandles.insertArguments(joined, 0, "first" + round, 10L);
        MethodHandle ofOne = MethodHandles.insertArguments(joined, 1, 1L, 2L, 3L, "last" + round, 4);
        return (String) joined.invokeExact("all", 5L, 6L, 7L, "of them", 8) + " "
                + (String) ofTwo.invokeExact(11L, 12L, "end" + round, 13) + " "
                + (String) ofOne.invokeExact("begin" + round);
    }

    private static String joined(String a, long b, long c, long d, String e, int f) {
        return a + ":" + b + ":" + c + ":" + d + ":" + e + ":" + f;
    }
}
