package samples.javacore.attach;

import com.sun.tools.attach.AgentLoadException;
import com.sun.tools.attach.VirtualMachine;
import com.sun.tools.attach.VirtualMachineDescriptor;
import java.lang.management.ManagementFactory;
import java.lang.management.ThreadInfo;
import java.lang.management.ThreadMXBean;
import java.util.Arrays;
import java.util.Properties;
import javax.management.MBeanServerConnection;
import javax.management.remote.JMXConnector;
import javax.management.remote.JMXConnectorFactory;
import javax.management.remote.JMXServiceURL;

/**
 * A tool that finds another VM, whose process has the number that is the first argument, and asks it
 * as JConsole asks a local process: it attaches, starts the agent and connects to it.
 */
public class AttachToolExample {
    private static final String ADDRESS = "com.sun.management.jmxremote.localConnectorAddress";

    public static void main(String[] args) throws Exception {
        String id = args[0];
        VirtualMachineDescriptor descriptor = VirtualMachine.list().stream()
                .filter(vm -> vm.id().equals(id))
                .findFirst()
                .orElseThrow(() -> new AssertionError("the VM is not in the list"));
        System.out.println("found: " + descriptor.displayName());

        VirtualMachine vm = VirtualMachine.attach(descriptor);
        Properties properties = vm.getSystemProperties();
        System.out.println("a property: " + properties.getProperty("sample.property"));
        System.out.println("separator: " + properties.getProperty("file.separator"));
        System.out.println("command: " + vm.getAgentProperties().getProperty("sun.java.command"));
        System.out.println("address: " + vm.getAgentProperties().getProperty(ADDRESS));
        String address = vm.startLocalManagementAgent();
        System.out.println("the same: " + address.equals(vm.getAgentProperties().getProperty(ADDRESS)));
        System.out.println("once: " + address.equals(vm.startLocalManagementAgent()));
        try {
            vm.loadAgentPath("/no/such/library", null);
        } catch (AgentLoadException e) {
            System.out.println("no such agent");
        }
        vm.detach();

        try (JMXConnector connector = JMXConnectorFactory.connect(new JMXServiceURL(address))) {
            MBeanServerConnection server = connector.getMBeanServerConnection();
            ThreadMXBean threads = ManagementFactory.newPlatformMXBeanProxy(
                    server, ManagementFactory.THREAD_MXBEAN_NAME, ThreadMXBean.class);
            String[] names = Arrays.stream(threads.getThreadInfo(threads.findDeadlockedThreads()))
                    .map(ThreadInfo::getThreadName)
                    .sorted()
                    .toArray(String[]::new);
            System.out.println("in a deadlock: " + Arrays.toString(names));
        }
    }
}
