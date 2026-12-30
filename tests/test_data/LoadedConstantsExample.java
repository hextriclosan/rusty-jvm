package samples.jit;

/**
 * Constants of the constant pool in hot loops, for the just-in-time compiler, which has what
 * {@code ldc} and its kin load in the code once the interpreter has loaded it: numbers of
 * each type, strings and classes.
 */
public class LoadedConstantsExample {
    public static void main(String[] args) {
        System.out.println("mixed: " + mixed(6000));
        System.out.println("parts: " + parts(6000));
        System.out.println("objects: " + objects(6000));
        System.out.println("a string is one object: " + same(6000));
    }

    // an `int` and two `long`s that no instruction has in itself
    static long mixed(int count) {
        int whole = 1;
        long wide = 1;
        for (int i = 0; i < count; i++) {
            whole = whole * 1103515245 + 123456789;
            wide = wide * 6364136223846793005L + 1442695040888963407L + whole;
        }
        return wide;
    }

    // a `float` and a `double`
    static double parts(int count) {
        float part = 1;
        double fine = 1;
        for (int i = 0; i < count; i++) {
            part = part * 0.999f + 123456.75f;
            fine = fine * 0.999999 + 1.0e-3 + part;
        }
        return fine;
    }

    // strings and classes
    static long objects(int count) {
        long sum = 0;
        for (int i = 0; i < count; i++) {
            String word = i % 2 == 0 ? "even" : "odd";
            Class<?> type = i % 3 == 0 ? String.class : int[].class;
            sum += word.length() + type.getName().length();
        }
        return sum;
    }

    // the string of a constant is one object, whichever code loads it
    static int same(int count) {
        int same = 0;
        for (int i = 0; i < count; i++) {
            if ("tick" == tick() && "tick".equals(tick())) {
                same++;
            }
        }
        return same;
    }

    static String tick() {
        return "tick";
    }
}
