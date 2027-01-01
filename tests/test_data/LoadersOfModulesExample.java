package samples.reflection.loadersofmodules;

import java.sql.DriverManager;
import java.sql.SQLException;
import java.util.List;

/** The class loaders of the classes of the JDK: each has the one that its module has. */
public class LoadersOfModulesExample {
    public static void main(String[] args) throws Exception {
        ClassLoader own = LoadersOfModulesExample.class.getClassLoader();
        for (String name : List.of(
                "java.util.List", "java.util.logging.Logger", "org.w3c.dom.Node",
                "java.sql.Connection", "java.sql.Timestamp", "java.net.http.HttpClient",
                "java.net.http.HttpResponse$BodyHandlers", "java.net.http.HttpResponse$BodySubscriber",
                "jdk.internal.net.http.ConnectionPool", "jdk.internal.net.http.HttpConnection",
                "com.sun.net.httpserver.HttpServer", "javax.tools.Tool",
                "com.sun.tools.javac.main.Arguments", "com.sun.tools.javac.main.Arguments$ErrorReporter",
                "sun.tools.jar.Main")) {
            Class<?> type = Class.forName(name, false, own);
            System.out.println(name + ": " + nameOf(type.getClassLoader()) + ", " + type.getModule() + ", "
                    + (type.getClassLoader() == type.getModule().getClassLoader()) + ", "
                    + nameOf(type.arrayType().getClassLoader()));
        }

        // classes that no loader was asked for: the VM found them as the program named them
        System.out.println(nameOf(java.sql.Date.class.getClassLoader()) + ", "
                + nameOf(java.sql.Date[].class.getClassLoader()) + ", "
                + nameOf(java.sql.Date.class.getSuperclass().getClassLoader()));
        for (Class<?> type : java.sql.Statement.class.getMethod("getConnection").getReturnType().getInterfaces()) {
            System.out.println(type + ": " + nameOf(type.getClassLoader()));
        }
        try {
            Class.forName("java.sql.Connection", false, null);
        } catch (ClassNotFoundException e) {
            System.out.println("not of the bootstrap loader: " + e.getMessage());
        }

        try {
            DriverManager.getConnection("jdbc:none");
        } catch (SQLException e) {
            StackTraceElement element = e.getStackTrace()[0];
            System.out.println(element.getClassLoaderName() + ", " + element.getModuleName() + ", " + element.getMethodName());
            System.out.println(String.valueOf(element).startsWith("java.sql"));
        }
    }

    private static String nameOf(ClassLoader loader) {
        return loader == null ? "none" : loader.getName();
    }
}
