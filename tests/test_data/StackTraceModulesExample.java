package samples.exceptions.stacktrace.modules;

import java.io.PrintWriter;
import java.io.StringWriter;
import java.util.Comparator;
import java.util.TreeSet;
import java.util.logging.Handler;
import java.util.logging.LogRecord;
import java.util.logging.Logger;

/**
 * What a stack trace element tells about the class of its frame: the module of the class, the
 * version of the module and the name of the class loader. A line of a stack trace starts with
 * the module of a class of the JDK.
 *
 * <p>The line numbers of the JDK's own files change with its release, so they are left out.
 */
public class StackTraceModulesExample {

    static void show(String what, StackTraceElement[] frames, int count) {
        System.out.println(what);
        for (int index = 0; index < count && index < frames.length; index++) {
            StackTraceElement frame = frames[index];
            System.out.print("  ");
            System.out.print(withoutLines(frame.toString()));
            System.out.print(" | module ");
            System.out.print(frame.getModuleName());
            System.out.print(" | version ");
            System.out.print(version(frame));
            System.out.print(" | loader ");
            System.out.println(frame.getClassLoaderName());
        }
    }

    static String withoutLines(String text) {
        return text.replaceAll(":[0-9]+\\)", ")");
    }

    /** A module of the JDK has the version of the JDK. */
    static String version(StackTraceElement frame) {
        String version = frame.getModuleVersion();
        if (version == null) {
            return "none";
        }
        return version.equals(System.getProperty("java.version")) ? "that of the JDK" : version;
    }

    static volatile boolean running;
    static volatile boolean done;

    static void deeper(int levels) {
        if (levels > 0) {
            deeper(levels - 1);
            return;
        }
        "abc".substring(2, 1);
    }

    public static void main(String[] args) throws Exception {
        // 1. a class of the program: no module, the loader of the application
        show("in the program", new Throwable().getStackTrace(), 3);

        // 2. called back by a class of java.base
        TreeSet<String> set = new TreeSet<>(new Comparator<String>() {
            @Override
            public int compare(String first, String second) {
                show("under java.base", new Throwable().getStackTrace(), 5);
                return first.compareTo(second);
            }
        });
        set.add("a");

        // 3. called back by a class of another module of the JDK
        Logger logger = Logger.getAnonymousLogger();
        logger.setUseParentHandlers(false);
        logger.addHandler(new Handler() {
            @Override
            public void publish(LogRecord record) {
                show("under java.logging", new Throwable().getStackTrace(), 6);
            }

            @Override
            public void flush() { }

            @Override
            public void close() { }
        });
        logger.info("a record");

        // 4. an exception that the JDK throws, printed
        try {
            deeper(2);
        } catch (RuntimeException thrown) {
            StringWriter text = new StringWriter();
            thrown.printStackTrace(new PrintWriter(text));
            System.out.print(withoutLines(text.toString()));
            show("its first and last frames",
                    new StackTraceElement[] {
                        thrown.getStackTrace()[0], thrown.getStackTrace()[thrown.getStackTrace().length - 1],
                    }, 2);
        }

        // 5. an exception that the VM throws in the program
        Object object = set;
        try {
            Integer number = (Integer) object;
        } catch (ClassCastException thrown) {
            show("a cast", thrown.getStackTrace(), 2);
        }
        try {
            int[] none = new int[0];
            none[1] = 1;
        } catch (ArrayIndexOutOfBoundsException thrown) {
            show("an index", thrown.getStackTrace(), 2);
        }

        // 6. the stack of a thread, of its own and of another thread
        show("of this thread", Thread.currentThread().getStackTrace(), 2);
        Thread busy = new Thread(() -> {
            running = true;
            while (!done) {
                Thread.onSpinWait();
            }
        }, "busy");
        busy.start();
        while (!running) {
            Thread.sleep(1);
        }
        boolean inThread = false;
        boolean inProgram = false;
        for (StackTraceElement frame : busy.getStackTrace()) {
            inThread |= "java.base".equals(frame.getModuleName()) && frame.getClassName().equals("java.lang.Thread");
            inProgram |= frame.getModuleName() == null && "app".equals(frame.getClassLoaderName());
        }
        System.out.print("of a thread that runs: in Thread of java.base ");
        System.out.print(inThread);
        System.out.print(", in the program ");
        System.out.println(inProgram);
        done = true;
        busy.join();

        // 7. an element that the program makes says what it was made with
        System.out.println(new StackTraceElement("app", "my.module", "1.0", "p.Type", "run", "Type.java", 7));
        System.out.println(new StackTraceElement("p.Type", "run", null, -2));
    }
}
