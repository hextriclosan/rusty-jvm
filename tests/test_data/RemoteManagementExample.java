package samples.javacore.management;

import java.lang.management.ManagementFactory;
import java.lang.management.MemoryMXBean;
import java.lang.management.RuntimeMXBean;
import java.lang.management.ThreadMXBean;
import java.util.Arrays;
import java.util.List;
import javax.management.MBeanServerConnection;
import javax.management.ObjectName;
import javax.management.remote.JMXConnector;
import javax.management.remote.JMXConnectorFactory;
import javax.management.remote.JMXConnectorServer;
import javax.management.remote.JMXConnectorServerFactory;
import javax.management.remote.JMXServiceURL;

/**
 * Asks the beans of the VM by remote calls, as JConsole does. The server and the client are in one
 * program, and the system picks the port.
 */
public class RemoteManagementExample {
    public static void main(String[] args) throws Exception {
        System.setProperty("java.rmi.server.hostname", "127.0.0.1");
        JMXConnectorServer server = JMXConnectorServerFactory.newJMXConnectorServer(
                new JMXServiceURL("service:jmx:rmi://127.0.0.1"), null, ManagementFactory.getPlatformMBeanServer());
        server.start();
        try (JMXConnector client = JMXConnectorFactory.connect(server.getAddress())) {
            MBeanServerConnection connection = client.getMBeanServerConnection();
            System.out.println("beans: " + (connection.getMBeanCount() > 10));

            RuntimeMXBean runtime = ManagementFactory.newPlatformMXBeanProxy(
                    connection, ManagementFactory.RUNTIME_MXBEAN_NAME, RuntimeMXBean.class);
            System.out.println("this process: " + runtime.getName().equals(ManagementFactory.getRuntimeMXBean().getName()));

            MemoryMXBean memory = ManagementFactory.newPlatformMXBeanProxy(
                    connection, ManagementFactory.MEMORY_MXBEAN_NAME, MemoryMXBean.class);
            System.out.println("heap: " + (memory.getHeapMemoryUsage().getMax() == Runtime.getRuntime().maxMemory()));
            memory.gc();

            ThreadMXBean threads = ManagementFactory.newPlatformMXBeanProxy(
                    connection, ManagementFactory.THREAD_MXBEAN_NAME, ThreadMXBean.class);
            List<String> names = Arrays.stream(threads.dumpAllThreads(true, true))
                    .map(info -> info.getThreadName())
                    .toList();
            System.out.println("main: " + names.contains("main"));
            System.out.println("deadlock: " + Arrays.toString(threads.findDeadlockedThreads()));

            ObjectName logging = new ObjectName("java.util.logging:type=Logging");
            System.out.println("operations: " + connection.getMBeanInfo(logging).getOperations().length);
            System.out.println("no such bean: " + connection.isRegistered(new ObjectName("no:type=Such")));
        }
        server.stop();
        System.out.println("stopped: " + !server.isActive());
        // threads of the remote calls stay for a while
        System.exit(0);
    }
}
