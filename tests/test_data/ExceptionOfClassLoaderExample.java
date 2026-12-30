package samples.reflection.forname.loaderexception;

/** What `Class.forName` gives when the class loader throws, returns null or returns another class. */
public class ExceptionOfClassLoaderExample {

    public static void main(String[] args) throws Exception {
        ClassLoader loader = new Loader();

        for (String name : new String[] {
                "wanted.Unchecked",
                "wanted.Failed",
                "wanted.NotFound",
                "wanted.NotFoundWithCause",
                "wanted.Nothing",
                "wanted.Another",
        }) {
            for (String asked : new String[] {name, "[L" + name + ";", "[[L" + name + ";"}) {
                find(asked, loader);
            }
        }

        // the loader works as before after what it threw
        System.out.println(Class.forName("java.lang.String", false, loader));
        System.out.println(Class.forName("[Ljava.lang.String;", false, loader));

        // the very exception that the loader made
        try {
            Class.forName("wanted.Same", false, loader);
        } catch (IllegalStateException e) {
            System.out.println("the same exception: " + (e == Loader.SAME));
        }
    }

    private static void find(String name, ClassLoader loader) {
        try {
            System.out.println(name + ": " + Class.forName(name, false, loader));
        } catch (Throwable t) {
            System.out.println(name + ": " + t + ", cause: " + t.getCause());
            for (StackTraceElement frame : t.getStackTrace()) {
                if (frame.getClassName().startsWith("samples.")) {
                    System.out.println("    at " + frame);
                }
            }
        }
    }

    static class Loader extends ClassLoader {
        static final IllegalStateException SAME = new IllegalStateException("made once");

        @Override
        public Class<?> loadClass(String name) throws ClassNotFoundException {
            switch (name) {
                case "wanted.Unchecked":
                    throw new IllegalArgumentException("no such name: " + name);
                case "wanted.Failed":
                    throw new LinkageError("cannot link " + name);
                case "wanted.NotFound":
                    throw new ClassNotFoundException("looked for " + name + " and found nothing");
                case "wanted.NotFoundWithCause":
                    throw new ClassNotFoundException(name, new java.io.IOException("disk is gone"));
                case "wanted.Same":
                    throw SAME;
                case "wanted.Nothing":
                    return null;
                case "wanted.Another":
                    return Thread.class;
                default:
                    return super.loadClass(name);
            }
        }
    }
}
