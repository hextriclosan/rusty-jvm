package samples.reflection.arrays.byname;

/**
 * {@code Class.forName} with the name of a class of arrays, as {@code Class.getName} gives it:
 * {@code [I}, {@code [[D}, {@code [Ljava.lang.String;}. The class of the elements is found by the
 * class loader and is not initialized. A name that is none of a class of arrays is refused.
 */
public class ClassOfArraysByNameExample {
    static class Loud {
        static {
            System.out.println("  Loud is initialized");
        }

        static int touched;
    }

    static class Quiet {
    }

    interface Shape {
    }

    public static void main(String[] args) throws Exception {
        primitives();
        objects();
        withALoader();
        elementsAreNotInitialized();
        roundTrip();
        refused();
    }

    private static void primitives() throws Exception {
        say("[Z", Class.forName("[Z") == boolean[].class);
        say("[B", Class.forName("[B") == byte[].class);
        say("[S", Class.forName("[S") == short[].class);
        say("[C", Class.forName("[C") == char[].class);
        say("[I", Class.forName("[I") == int[].class);
        say("[F", Class.forName("[F") == float[].class);
        say("[J", Class.forName("[J") == long[].class);
        say("[D", Class.forName("[D") == double[].class);
        say("[[I", Class.forName("[[I") == int[][].class);
        say("[[[J", Class.forName("[[[J") == long[][][].class);
        Class<?> ints = Class.forName("[I");
        say("  it is the class of arrays", ints.isArray() + " " + ints.getComponentType() + " " + ints.getName()
                + " " + ints.getSimpleName() + " " + ints.getSuperclass().getName());
    }

    private static void objects() throws Exception {
        say("[Ljava.lang.String;", Class.forName("[Ljava.lang.String;") == String[].class);
        say("[[Ljava.lang.Object;", Class.forName("[[Ljava.lang.Object;") == Object[][].class);
        say("[Ljava.util.Map$Entry;", Class.forName("[Ljava.util.Map$Entry;") == java.util.Map.Entry[].class);
        String quiet = "[Lsamples.reflection.arrays.byname.ClassOfArraysByNameExample$Quiet;";
        say("a class of the program", Class.forName(quiet) == Quiet[].class);
        say("  twice", Class.forName(quiet) == Class.forName(quiet));
        String shapes = "[[Lsamples.reflection.arrays.byname.ClassOfArraysByNameExample$Shape;";
        say("an interface of the program", Class.forName(shapes) == Shape[][].class);
        // a class that the program has not used yet
        Class<?> lists = Class.forName("[Ljava.util.concurrent.CopyOnWriteArraySet;");
        say("a class not used yet", lists.getName() + " " + lists.getComponentType().getName());
    }

    private static void withALoader() throws Exception {
        ClassLoader loader = ClassOfArraysByNameExample.class.getClassLoader();
        say("by the loader of the program", Class.forName("[I", false, loader) == int[].class);
        say("  of a class of the program",
                Class.forName("[Lsamples.reflection.arrays.byname.ClassOfArraysByNameExample$Quiet;", true, loader) == Quiet[].class);
        say("by the platform loader", Class.forName("[[S", true, ClassLoader.getPlatformClassLoader()) == short[][].class);
        say("  of a class of the JDK",
                Class.forName("[Ljava.lang.Integer;", false, ClassLoader.getPlatformClassLoader()) == Integer[].class);
        say("by no loader", Class.forName("[D", true, null) == double[].class);
        say("  of a class of the JDK", Class.forName("[Ljava.lang.Thread;", false, null) == Thread[].class);
        // a loader loads no class of arrays by itself
        try {
            say("loadClass", loader.loadClass("[I"));
        } catch (ClassNotFoundException e) {
            say("loadClass", "ClassNotFoundException " + e.getMessage());
        }
    }

    private static void elementsAreNotInitialized() throws Exception {
        String loud = "samples.reflection.arrays.byname.ClassOfArraysByNameExample$Loud";
        Class<?> arrays = Class.forName("[L" + loud + ";");
        say("the class of arrays of Loud", arrays.getComponentType().getSimpleName());
        Class<?> more = Class.forName("[[L" + loud + ";", true, ClassOfArraysByNameExample.class.getClassLoader());
        say("and of arrays of arrays", more.getName().length());
        say("an array of it", java.lang.reflect.Array.getLength(java.lang.reflect.Array.newInstance(arrays.getComponentType(), 2)));
        say("now the class itself", Class.forName(loud).getSimpleName());
    }

    private static void roundTrip() throws Exception {
        Object[] arrays = {new int[0], new long[0][0], new String[0], new Quiet[0][0][0], new Shape[0], new Object[0][0]};
        StringBuilder same = new StringBuilder();
        for (Object array : arrays) {
            same.append(Class.forName(array.getClass().getName()) == array.getClass()).append(' ');
        }
        say("by the name that the class gives", same.toString().trim());

        String deepest = "[".repeat(255) + "I";
        say("255 dimensions", Class.forName(deepest).getName().length());
    }

    private static void refused() {
        ClassLoader loader = ClassOfArraysByNameExample.class.getClassLoader();
        for (String name : new String[]{
                "[", "[[", "[L", "[L;", "[Ljava.lang.String", "[java.lang.String;", "[Ljava.lang.String;;",
                "[Ljava.lang.String;x", "[X", "[V", "[II", "[I;", "[i", "[Lint;", "[LI;", "[[",
                "[Ljava/lang/String;", "[L[I;", "[Lno.such.Class;", "[[Lno.such.Class;",
                "I", "Z", "V", "int", "int[]", "java.lang.String[]", "Ljava.lang.String;", "", " [I", "[I ",
                "[LJ;", "[[LV;",
                "[".repeat(256) + "I", "[".repeat(256) + "Ljava.lang.String;"}) {
            refuse(null, name, true, loader);
        }
        refuse("by no loader", "[X", true, null);
        refuse("by no loader", "no.such.Class", false, null);
        refuse("by no loader", "I", false, null);
        refuse("by no loader", "[LI;", false, null);
        refuse("by no loader", "java.lang.String[]", false, null);
        refuse("by no loader", "java/lang/String", false, null);
        refuse(null, "java/lang/String", false, loader);
        refuse(null, "no.such.Class", false, loader);
        refuse("by no loader", "[Lno.such.Class;", false, null);
        refuse("by no loader", "[Ljava.lang.String", false, null);
        try {
            Class.forName(null);
            say("no name", "found");
        } catch (Exception e) {
            say("no name", e.getClass().getSimpleName());
        }
    }

    private static void refuse(String how, String name, boolean initialize, ClassLoader loader) {
        String shown = name.length() > 60 ? name.substring(0, 3) + "..." + name.length() : name;
        String what = how == null ? "'" + shown + "'" : how + " '" + shown + "'";
        try {
            Class<?> found = Class.forName(name, initialize, loader);
            say(what, "found " + found.getName());
        } catch (ClassNotFoundException e) {
            String message = e.getMessage();
            say(what, "ClassNotFoundException " + (message != null && message.length() > 60 ? message.length() : message));
        } catch (RuntimeException | LinkageError e) {
            say(what, e.getClass().getSimpleName() + " " + e.getMessage());
        }
    }

    private static void say(String what, Object value) {
        System.out.println(what + ": " + value);
    }
}
