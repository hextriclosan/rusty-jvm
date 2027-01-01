package samples.javacore.management;

import com.sun.management.GcInfo;
import java.lang.management.BufferPoolMXBean;
import java.lang.management.ClassLoadingMXBean;
import java.lang.management.GarbageCollectorMXBean;
import java.lang.management.ManagementFactory;
import java.lang.management.MemoryMXBean;
import java.lang.management.MemoryPoolMXBean;
import java.lang.management.MemoryType;
import java.lang.management.MemoryUsage;
import java.lang.management.OperatingSystemMXBean;
import java.lang.management.RuntimeMXBean;
import java.util.Arrays;
import java.util.List;
import java.util.Objects;
import javax.management.MBeanServer;
import javax.management.ObjectName;
import javax.management.openmbean.CompositeData;

/**
 * What a program can ask the VM about itself. The numbers and the names of the collectors are
 * those of one VM and one run, so this prints what is true of every VM.
 */
public class ManagementExample {
    public interface CounterMBean {
        int getCount();

        void add(int more);
    }

    public static class Counter implements CounterMBean {
        private int count;

        @Override
        public int getCount() {
            return count;
        }

        @Override
        public void add(int more) {
            count += more;
        }
    }

    public static void main(String[] args) throws Exception {
        runtime();
        classes();
        memory();
        pools();
        collectors();
        operatingSystem();
        buffers();
        server();
    }

    private static void runtime() {
        System.out.println("-- the runtime");
        RuntimeMXBean runtime = ManagementFactory.getRuntimeMXBean();
        long now = System.currentTimeMillis();
        System.out.println("version: " + runtime.getManagementSpecVersion());
        System.out.println("specification: " + runtime.getSpecVersion());
        System.out.println("process: " + (runtime.getPid() == ProcessId.ofName(runtime.getName())));
        System.out.println("started: " + (runtime.getStartTime() > 0 && runtime.getStartTime() <= now));
        long uptime = runtime.getUptime();
        System.out.println("uptime: " + (uptime >= 0 && uptime <= runtime.getUptime()));
        System.out.println("class path: "
                + runtime.getClassPath().equals(System.getProperty("java.class.path")));
        System.out.println("no class path among the options: "
                + runtime.getInputArguments().stream().noneMatch(option -> option.contains("class.path")));
    }

    /** The id of the process in the name of the bean, `id@host`. */
    private static class ProcessId {
        static long ofName(String name) {
            return Long.parseLong(name.substring(0, name.indexOf('@')));
        }
    }

    private static void classes() {
        System.out.println("-- the classes");
        ClassLoadingMXBean classes = ManagementFactory.getClassLoadingMXBean();
        long before = classes.getTotalLoadedClassCount();
        // a class of its own
        new Object() {
        };
        System.out.println("more: " + (classes.getTotalLoadedClassCount() > before));
        System.out.println("unloaded: " + classes.getUnloadedClassCount());
        System.out.println("loaded: " + (classes.getLoadedClassCount() >= before));
        System.out.println("logged: " + classes.isVerbose());
    }

    private static void memory() {
        System.out.println("-- the memory");
        MemoryMXBean memory = ManagementFactory.getMemoryMXBean();
        MemoryUsage heap = memory.getHeapMemoryUsage();
        System.out.println("heap: " + isUsage(heap));
        System.out.println("most: " + (heap.getMax() == Runtime.getRuntime().maxMemory()));
        System.out.println("no limit outside it: " + memory.getNonHeapMemoryUsage().getMax());
        System.out.println("to finalize: " + memory.getObjectPendingFinalizationCount());

        byte[][] held = new byte[64][];
        long before = memory.getHeapMemoryUsage().getUsed();
        for (int i = 0; i < held.length; i++) {
            held[i] = new byte[512 * 1024];
        }
        // a heap of regions counts whole ones, and a collection takes other objects off
        long after = memory.getHeapMemoryUsage().getUsed();
        System.out.println("used by " + held.length + " arrays: " + (after > before || collections() > 0));
        System.out.println("logged: " + memory.isVerbose());
    }

    private static boolean isUsage(MemoryUsage usage) {
        return usage.getUsed() >= 0
                && usage.getUsed() <= usage.getCommitted()
                && usage.getCommitted() <= usage.getMax();
    }

    private static long collections() {
        return ManagementFactory.getGarbageCollectorMXBeans().stream()
                .mapToLong(GarbageCollectorMXBean::getCollectionCount)
                .sum();
    }

    private static void pools() {
        System.out.println("-- the pools of the heap");
        List<MemoryPoolMXBean> pools = ManagementFactory.getMemoryPoolMXBeans().stream()
                .filter(pool -> pool.getType() == MemoryType.HEAP)
                .toList();
        System.out.println("some: " + !pools.isEmpty());
        System.out.println("valid: " + pools.stream().allMatch(MemoryPoolMXBean::isValid));
        System.out.println("managed: "
                + pools.stream().allMatch(pool -> pool.getMemoryManagerNames().length > 0));
        long peak = pools.stream().mapToLong(pool -> pool.getPeakUsage().getUsed()).sum();
        System.out.println("peak: " + (peak > 0));
        pools.forEach(MemoryPoolMXBean::resetPeakUsage);
        // the same beans, whoever asks
        System.out.println("same: " + pools.equals(ManagementFactory.getMemoryPoolMXBeans().stream()
                .filter(pool -> pool.getType() == MemoryType.HEAP)
                .toList()));
    }

    private static void collectors() {
        System.out.println("-- the collectors");
        List<GarbageCollectorMXBean> collectors = ManagementFactory.getGarbageCollectorMXBeans();
        List<String> pools = ManagementFactory.getMemoryPoolMXBeans().stream()
                .map(MemoryPoolMXBean::getName)
                .toList();
        System.out.println("of known pools: " + collectors.stream()
                .flatMap(collector -> Arrays.stream(collector.getMemoryPoolNames()))
                .allMatch(pools::contains));

        long before = collections();
        System.gc();
        System.out.println("collected: " + (collections() > before));
        System.out.println("time: "
                + collectors.stream().allMatch(collector -> collector.getCollectionTime() >= 0));

        // of the collectors that ran
        List<GcInfo> last = collectors.stream()
                .map(collector -> ((com.sun.management.GarbageCollectorMXBean) collector).getLastGcInfo())
                .filter(Objects::nonNull)
                .toList();
        System.out.println("a last collection: " + !last.isEmpty());
        System.out.println("its time: " + last.stream().allMatch(info -> info.getId() > 0
                && info.getStartTime() <= info.getEndTime()
                && info.getDuration() == info.getEndTime() - info.getStartTime()));
        System.out.println("before and after: " + last.stream().allMatch(info ->
                info.getMemoryUsageBeforeGc().keySet().equals(info.getMemoryUsageAfterGc().keySet())));
        System.out.println("threads: "
                + last.stream().allMatch(info -> (Integer) info.get("GcThreadCount") > 0));
    }

    private static void operatingSystem() {
        System.out.println("-- the operating system");
        OperatingSystemMXBean system = ManagementFactory.getOperatingSystemMXBean();
        System.out.println(system.getName().equals(System.getProperty("os.name"))
                + ", " + system.getArch().equals(System.getProperty("os.arch"))
                + ", " + system.getVersion().equals(System.getProperty("os.version")));
        System.out.println("processors: "
                + (system.getAvailableProcessors() == Runtime.getRuntime().availableProcessors()));
        boolean windows = system.getName().startsWith("Windows");
        System.out.println("load: " + (windows == system.getSystemLoadAverage() < 0));

        var more = (com.sun.management.OperatingSystemMXBean) system;
        long total = more.getTotalMemorySize();
        System.out.println("total: " + total);
        System.out.println("free: " + (more.getFreeMemorySize() > 0 && more.getFreeMemorySize() <= total));
        System.out.println("swap: " + (more.getFreeSwapSpaceSize() <= more.getTotalSwapSpaceSize()));
        // not on s390x, whose CI runs the reference JVM under QEMU, which tells it of 0 bytes
        boolean isTold = !"s390x".equals(System.getProperty("os.arch"));
        System.out.println("committed: " + (!isTold || more.getCommittedVirtualMemorySize() > 0));
        System.out.println("time: " + (more.getProcessCpuTime() > 0));
        System.out.println("loads: " + (more.getCpuLoad() <= 1) + ", " + (more.getProcessCpuLoad() <= 1));
        if (more instanceof com.sun.management.UnixOperatingSystemMXBean unix) {
            long open = unix.getOpenFileDescriptorCount();
            System.out.println("files: " + (open > 0 && open <= unix.getMaxFileDescriptorCount()));
        }
    }

    private static void buffers() {
        System.out.println("-- the buffers");
        for (BufferPoolMXBean pool : ManagementFactory.getPlatformMXBeans(BufferPoolMXBean.class)) {
            System.out.println(pool.getName() + ": " + (pool.getCount() >= 0));
        }
    }

    private static void server() throws Exception {
        System.out.println("-- the server of the beans");
        MBeanServer server = ManagementFactory.getPlatformMBeanServer();
        ObjectName name = new ObjectName("samples:type=Counter");
        server.registerMBean(new Counter(), name);
        server.invoke(name, "add", new Object[] {3}, new String[] {"int"});
        System.out.println("count: " + server.getAttribute(name, "Count"));
        server.unregisterMBean(name);
        System.out.println("there: " + server.isRegistered(name));

        CompositeData heap = (CompositeData)
                server.getAttribute(new ObjectName("java.lang:type=Memory"), "HeapMemoryUsage");
        System.out.println("heap: " + isUsage(MemoryUsage.from(heap)));
        System.out.println("of the platform: " + server.isRegistered(
                new ObjectName("java.lang:type=OperatingSystem")));
    }
}
