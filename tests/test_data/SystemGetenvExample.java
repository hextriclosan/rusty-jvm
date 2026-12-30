package samples.system.getenv;

import java.util.Map;
import java.util.TreeMap;

/**
 * The environment of the process by System.getenv: one variable by its name, a variable with
 * an empty value, one with a `=` in its value, one that is not set, and all of them as a map
 * that cannot be changed. The test sets the variables whose names start with RUSTY_JVM_TEST_.
 */
public class SystemGetenvExample {
    public static void main(String[] args) {
        System.out.println("one: " + System.getenv("RUSTY_JVM_TEST_ONE"));
        System.out.println("empty: [" + System.getenv("RUSTY_JVM_TEST_EMPTY") + "]");
        System.out.println("with equals: " + System.getenv("RUSTY_JVM_TEST_WITH_EQUALS"));
        System.out.println("not set: " + System.getenv("RUSTY_JVM_TEST_NOT_SET"));
        // a name is as it is written on a Unix, and in any case of its letters on Windows
        System.out.println("in lower case: " + System.getenv("rusty_jvm_test_one"));

        Map<String, String> all = System.getenv();
        Map<String, String> ofTheTest = new TreeMap<>();
        for (Map.Entry<String, String> variable : all.entrySet()) {
            if (variable.getKey().startsWith("RUSTY_JVM_TEST_")) {
                ofTheTest.put(variable.getKey(), variable.getValue());
            }
        }
        System.out.println("of the test: " + ofTheTest);
        System.out.println("has a path: " + (all.containsKey("PATH") || all.containsKey("Path")));
        System.out.println("the same map again: " + (all == System.getenv()));
        try {
            all.put("RUSTY_JVM_TEST_NEW", "1");
        } catch (UnsupportedOperationException e) {
            System.out.println("put: " + e.getClass().getName());
        }
        try {
            System.getenv(null);
        } catch (NullPointerException e) {
            System.out.println("no name: " + e.getClass().getName());
        }
    }
}
