package samples.javacore.management;

import java.lang.management.ManagementFactory;
import java.util.Arrays;
import java.util.Comparator;
import java.util.Map;
import java.util.TreeMap;
import javax.management.Descriptor;
import javax.management.MBeanException;
import javax.management.MBeanOperationInfo;
import javax.management.MBeanServer;
import javax.management.ObjectName;
import javax.management.ReflectionException;
import javax.management.RuntimeMBeanException;

/** The commands of {@code jcmd} by the bean for them, as JConsole shows and calls them. */
public class DiagnosticCommandsExample {
    private static final MBeanServer SERVER = ManagementFactory.getPlatformMBeanServer();
    private static ObjectName name;

    public static void main(String[] args) throws Exception {
        name = new ObjectName("com.sun.management:type=DiagnosticCommand");
        Map<String, MBeanOperationInfo> operations = new TreeMap<>();
        Arrays.stream(SERVER.getMBeanInfo(name).getOperations()).forEach(it -> operations.put(it.getName(), it));
        for (String operation : new String[] {"gcRun", "gcHeapInfo", "gcClassHistogram", "vmVersion"}) {
            MBeanOperationInfo info = operations.get(operation);
            Descriptor descriptor = info.getDescriptor();
            System.out.println(operation + ": " + info.getReturnType() + ", " + info.getSignature().length
                    + " arguments, " + descriptor.getFieldValue("dcmd.name")
                    + ", " + descriptor.getFieldValue("dcmd.vmImpact"));
            System.out.println("  " + info.getDescription());
        }
        for (String[] argument : new String[][] {
                {"gcClassHistogram", "-all"}, {"threadPrint", "-l"}, {"help", "command name"}}) {
            Descriptor arguments = (Descriptor) operations.get(argument[0]).getDescriptor()
                    .getFieldValue("dcmd.arguments");
            Descriptor of = (Descriptor) arguments.getFieldValue(argument[1]);
            System.out.println(argument[1] + ": " + Arrays.stream(of.getFieldNames())
                    .sorted(Comparator.naturalOrder())
                    .map(field -> field.substring("dcmd.arg.".length()) + "=" + of.getFieldValue(field))
                    .toList());
        }

        System.out.println("[" + SERVER.invoke(name, "gcRun", null, null) + "]");
        System.out.println(call("help", "GC.run"));
        System.out.println(call("help", "No.such"));
        System.out.println(SERVER.invoke(name, "vmVersion", null, null).toString().contains("\nJDK "));
        String histogram = call("gcClassHistogram", "-all");
        String[] lines = histogram.split("\\R");
        System.out.println(lines[0]);
        System.out.println(Arrays.stream(lines).anyMatch(line ->
                line.matches(" *\\d+: +\\d+ +\\d+  java\\.lang\\.String \\(java\\.base@.*\\)")));
        System.out.println(lines[lines.length - 1].matches("Total +\\d+ +\\d+"));
        System.out.println(call("threadPrint").contains("\"main\" #"));
        System.out.println("of other beans: " + operations.containsKey("gcHeapDump")
                + ", " + operations.containsKey("managementAgentStop"));
        refused("gcClassHistogram", "much", "more");
    }

    private static String call(String operation, String... arguments) throws Exception {
        return (String) SERVER.invoke(name, operation, new Object[] {arguments}, new String[] {String[].class.getName()});
    }

    private static void refused(String operation, String... arguments) throws Exception {
        try {
            System.out.println(call(operation, arguments));
        } catch (RuntimeMBeanException | MBeanException | ReflectionException e) {
            System.out.println(e.getCause());
        } catch (IllegalArgumentException e) {
            System.out.println(e);
        }
    }
}
