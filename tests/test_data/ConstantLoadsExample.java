package samples.javacore.constantloads;

import java.util.function.Function;

/**
 * The constants that a program loads from the constant pool of its classes: numbers of each
 * type, strings and classes. A constant is the same each time it is loaded, in a loop, in
 * another method, in a lambda and in another thread; a string is one object wherever it is
 * written; and each class has its own constants.
 */
public class ConstantLoadsExample {

    static final int[] MANY = {100000, 100007, 100014, 100021, 100028, 100035, 100042, 100049, 100056, 100063, 100070, 100077, 100084, 100091, 100098, 100105, 100112, 100119, 100126, 100133, 100140, 100147, 100154, 100161, 100168, 100175, 100182, 100189, 100196, 100203, 100210, 100217, 100224, 100231, 100238, 100245, 100252, 100259, 100266, 100273, 100280, 100287, 100294, 100301, 100308, 100315, 100322, 100329, 100336, 100343, 100350, 100357, 100364, 100371, 100378, 100385, 100392, 100399, 100406, 100413, 100420, 100427, 100434, 100441, 100448, 100455, 100462, 100469, 100476, 100483, 100490, 100497, 100504, 100511, 100518, 100525, 100532, 100539, 100546, 100553, 100560, 100567, 100574, 100581, 100588, 100595, 100602, 100609, 100616, 100623, 100630, 100637, 100644, 100651, 100658, 100665, 100672, 100679, 100686, 100693, 100700, 100707, 100714, 100721, 100728, 100735, 100742, 100749, 100756, 100763, 100770, 100777, 100784, 100791, 100798, 100805, 100812, 100819, 100826, 100833, 100840, 100847, 100854, 100861, 100868, 100875, 100882, 100889, 100896, 100903, 100910, 100917, 100924, 100931, 100938, 100945, 100952, 100959, 100966, 100973, 100980, 100987, 100994, 101001, 101008, 101015, 101022, 101029, 101036, 101043, 101050, 101057, 101064, 101071, 101078, 101085, 101092, 101099, 101106, 101113, 101120, 101127, 101134, 101141, 101148, 101155, 101162, 101169, 101176, 101183, 101190, 101197, 101204, 101211, 101218, 101225, 101232, 101239, 101246, 101253, 101260, 101267, 101274, 101281, 101288, 101295, 101302, 101309, 101316, 101323, 101330, 101337, 101344, 101351, 101358, 101365, 101372, 101379, 101386, 101393, 101400, 101407, 101414, 101421, 101428, 101435, 101442, 101449, 101456, 101463, 101470, 101477, 101484, 101491, 101498, 101505, 101512, 101519, 101526, 101533, 101540, 101547, 101554, 101561, 101568, 101575, 101582, 101589, 101596, 101603, 101610, 101617, 101624, 101631, 101638, 101645, 101652, 101659, 101666, 101673, 101680, 101687, 101694, 101701, 101708, 101715, 101722, 101729, 101736, 101743, 101750, 101757, 101764, 101771, 101778, 101785, 101792, 101799, 101806, 101813, 101820, 101827, 101834, 101841, 101848, 101855, 101862, 101869, 101876, 101883, 101890, 101897, 101904, 101911, 101918, 101925, 101932, 101939, 101946, 101953, 101960, 101967, 101974, 101981, 101988, 101995, 102002, 102009, 102016, 102023, 102030, 102037, 102044, 102051, 102058, 102065, 102072, 102079, 102086, 102093};
    static final String[] TEXTS = {"t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9", "t10", "t11", "t12", "t13", "t14", "t15", "t16", "t17", "t18", "t19", "t20", "t21", "t22", "t23", "t24", "t25", "t26", "t27", "t28", "t29", "t30", "t31", "t32", "t33", "t34", "t35", "t36", "t37", "t38", "t39", "t40", "t41", "t42", "t43", "t44", "t45", "t46", "t47", "t48", "t49", "t50", "t51", "t52", "t53", "t54", "t55", "t56", "t57", "t58", "t59", "t60", "t61", "t62", "t63", "t64", "t65", "t66", "t67", "t68", "t69", "t70", "t71", "t72", "t73", "t74", "t75", "t76", "t77", "t78", "t79", "t80", "t81", "t82", "t83", "t84", "t85", "t86", "t87", "t88", "t89", "t90", "t91", "t92", "t93", "t94", "t95", "t96", "t97", "t98", "t99", "t100", "t101", "t102", "t103", "t104", "t105", "t106", "t107", "t108", "t109", "t110", "t111", "t112", "t113", "t114", "t115", "t116", "t117", "t118", "t119"};

    interface Named {
        default String name() {
            return "a default name";
        }
    }

    static class First implements Named {
        static final String MARK = mark();

        static String mark() {
            return "marked in the initializer";
        }

        int number() {
            return 1000001;
        }

        long wide() {
            return 5000000001L;
        }

        String text() {
            return "of the first";
        }

        String shared() {
            return "shared";
        }

        Class<?> type() {
            return First.class;
        }
    }

    static class Second implements Named {
        int number() {
            return 2000002;
        }

        long wide() {
            return 6000000002L;
        }

        String text() {
            return "of the second";
        }

        String shared() {
            return "shared";
        }

        Class<?> type() {
            return Second.class;
        }

        @Override
        public String name() {
            return "a name of its own";
        }
    }

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    static String of(int... numbers) {
        StringBuilder text = new StringBuilder();
        for (int number : numbers) {
            text.append(number).append(' ');
        }
        return text.toString().trim();
    }

    static String of(float... numbers) {
        StringBuilder text = new StringBuilder();
        for (float number : numbers) {
            text.append(number).append(' ');
        }
        return text.toString().trim();
    }

    static String of(long... numbers) {
        StringBuilder text = new StringBuilder();
        for (long number : numbers) {
            text.append(number).append(' ');
        }
        return text.toString().trim();
    }

    static String of(double... numbers) {
        StringBuilder text = new StringBuilder();
        for (double number : numbers) {
            text.append(number).append(' ');
        }
        return text.toString().trim();
    }

    static int ints(int round) {
        return 1000000 + round % 2 * 70000;
    }

    static String word(int number) {
        switch (number % 3) {
            case 0:
                return "zero";
            case 1:
                return "one";
            default:
                return "two";
        }
    }

    static int number(String word) {
        switch (word) {
            case "zero":
                return 0;
            case "one":
                return 1;
            case "two":
                return 2;
            default:
                return -1;
        }
    }

    public static void main(String[] args) throws Exception {
        // 1. numbers of each type, with every bit of them: each is loaded where it is written,
        // and not put into a string by the compiler
        say("ints", of(100000, Integer.MIN_VALUE, Integer.MAX_VALUE, 0x7fff0001, -32769));
        say("floats", of(1.5f, -0.0f, Float.MIN_VALUE, Float.MAX_VALUE, 3.4e38f, Float.NEGATIVE_INFINITY) + " "
                + Integer.toHexString(Float.floatToRawIntBits(Float.NaN)));
        say("longs", of(123456789012345L, Long.MIN_VALUE, Long.MAX_VALUE, 0x100000000L, 0xffffffffL, -2L));
        say("doubles", of(3.141592653589793, -0.0, Double.MIN_VALUE, Double.MAX_VALUE, 1e-300, Double.NEGATIVE_INFINITY)
                + " " + Long.toHexString(Double.doubleToRawLongBits(Double.NaN)));

        // 2. the same each time, and in a loop
        long sum = 0;
        double ratio = 0;
        for (int round = 0; round < 1000; round++) {
            sum += ints(round) + 4000000000L;
            ratio += 0.001;
        }
        say("a thousand rounds", sum + " " + (float) ratio);
        int texts = 0;
        for (int round = 0; round < 300; round++) {
            texts += number(word(round)) + "a text".length();
        }
        say("three hundred words", texts);

        // 3. a string is one object wherever it is written, and a class is its one mirror
        First first = new First();
        Second second = new Second();
        String shared = "shared";
        say("one string in three classes", (shared == first.shared()) + " " + (first.shared() == second.shared()) + " "
                + (first.shared() == first.shared()));
        say("a string that was made", (new String("shared") == shared) + " " + (new String("shared").intern() == shared)
                + " " + (("sha" + "red") == shared));
        say("classes", (first.type() == first.getClass()) + " " + (second.type() == Second.class) + " "
                + (first.type() == second.type()) + " " + int[].class.getName() + " " + String[][].class.getSimpleName()
                + " " + Named.class.isInterface() + " " + (Runnable.class == Runnable.class));

        // 4. each class has its own constants
        say("of two classes", first.number() + " " + second.number() + " " + first.wide() + " " + second.wide() + " "
                + first.text() + ", " + second.text() + ", " + first.name() + ", " + second.name() + ", " + First.MARK);

        // 5. a class with more constants than one byte counts
        long many = 0;
        for (int number : MANY) {
            many += number;
        }
        StringBuilder joined = new StringBuilder();
        for (int index = 0; index < TEXTS.length; index += 17) {
            joined.append(TEXTS[index]).append(' ');
        }
        say("three hundred ints, and some of the texts", many + " " + MANY[299] + " " + joined.toString().trim() + " "
                + (TEXTS[119] == "t119"));

        // 6. in a lambda, and in threads that load at once
        Function<Integer, String> lambda = number -> "in a lambda " + (number + 7000007) + " "
                + (number + 8000000008L) + " " + (number * 2.5f) + " " + (number * 0.125);
        say("a lambda", lambda.apply(3));
        String[] seen = new String[8];
        Class<?>[] types = new Class<?>[8];
        long[] sums = new long[8];
        Thread[] threads = new Thread[8];
        for (int index = 0; index < threads.length; index++) {
            int id = index;
            threads[index] = new Thread(() -> {
                for (int round = 0; round < 500; round++) {
                    seen[id] = "loaded at once";
                    types[id] = Second.class;
                    sums[id] += 9000009 + 10000000010L + (long) (0.5 * round) + "loaded at once".length();
                }
            });
        }
        for (Thread thread : threads) {
            thread.start();
        }
        for (Thread thread : threads) {
            thread.join();
        }
        boolean one = true;
        long total = 0;
        for (int index = 0; index < threads.length; index++) {
            one &= seen[index] == "loaded at once" && seen[index] == seen[0] && types[index] == second.getClass();
            total += sums[index];
        }
        say("eight threads, the same string and class for all", one + " " + total);
    }
}
