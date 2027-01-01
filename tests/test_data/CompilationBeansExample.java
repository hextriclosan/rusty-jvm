package samples.javacore.management;

import com.sun.management.GcInfo;
import java.lang.management.CompilationMXBean;
import java.lang.management.GarbageCollectorMXBean;
import java.lang.management.ManagementFactory;
import java.lang.management.MemoryManagerMXBean;
import java.lang.management.MemoryPoolMXBean;
import java.lang.management.MemoryType;
import java.lang.management.MemoryUsage;
import java.util.Arrays;
import java.util.List;
import java.util.Set;
import java.util.TreeSet;
import javax.management.MBeanServer;
import javax.management.ObjectName;

/**
 * What a program can ask the VM about its compiler and about the machine code that it made. The
 * name of the compiler and the numbers are those of one VM, so this prints what is true of every
 * VM. Started with {@code -Xint}, a VM has no bean for a compiler.
 */
public class CompilationBeansExample {
    public static void main(String[] args) throws Exception {
        CompilationMXBean compiler = ManagementFactory.getCompilationMXBean();
        MBeanServer server = ManagementFactory.getPlatformMBeanServer();
        System.out.println("registered: " + server.isRegistered(new ObjectName("java.lang:type=Compilation")));
        System.out.println("a compiler: " + (compiler != null));

        MemoryUsage before = code();
        long sum = hot();
        System.out.println("sum: " + sum);
        if (compiler != null) {
            System.out.println("a name: " + !compiler.getName().isBlank());
            System.out.println("the property: "
                    + compiler.getName().equals(System.getProperty("sun.management.compiler")));
            System.out.println("measured: " + compiler.isCompilationTimeMonitoringSupported());
            long time = compiler.getTotalCompilationTime();
            System.out.println("time: " + (time >= 0 && time <= compiler.getTotalCompilationTime()));
            System.out.println("more code: " + (code().getUsed() > before.getUsed()));
        }
        pools();
        collection();
    }

    /** Calls a method often enough that every VM with a compiler compiles it. */
    private static long hot() throws InterruptedException {
        long sum = 0;
        for (int i = 0; i < 300_000; i++) {
            sum += mixed(i);
        }
        // a VM can compile on a thread of its own
        Thread.sleep(200);
        return sum;
    }

    private static int mixed(int value) {
        int mixed = value;
        for (int i = 0; i < 10; i++) {
            mixed = mixed * 31 + (mixed >>> 7) + i;
        }
        return mixed;
    }

    /** What all the pools of machine code hold together: a VM can have more than one. */
    private static MemoryUsage code() {
        long used = 0;
        long committed = 0;
        for (MemoryPoolMXBean pool : codePools()) {
            used += pool.getUsage().getUsed();
            committed += pool.getUsage().getCommitted();
        }
        return new MemoryUsage(0, used, committed, -1);
    }

    private static List<MemoryPoolMXBean> codePools() {
        return ManagementFactory.getMemoryPoolMXBeans().stream()
                .filter(pool -> pool.getName().startsWith("Code"))
                .toList();
    }

    private static void pools() {
        System.out.println("-- the pools of the machine code");
        List<MemoryPoolMXBean> pools = codePools();
        System.out.println("some: " + !pools.isEmpty());
        System.out.println("outside the heap: "
                + pools.stream().allMatch(pool -> pool.getType() == MemoryType.NON_HEAP));
        System.out.println("peak: " + pools.stream()
                .allMatch(pool -> pool.getUsage().getUsed() <= pool.getPeakUsage().getCommitted()));
        System.out.println("collected: "
                + pools.stream().anyMatch(pool -> pool.getCollectionUsage() != null));
        Set<String> managers = new TreeSet<>();
        pools.forEach(pool -> managers.addAll(Arrays.asList(pool.getMemoryManagerNames())));
        System.out.println("managers: " + managers);
        for (MemoryManagerMXBean manager : ManagementFactory.getMemoryManagerMXBeans()) {
            if (managers.contains(manager.getName())) {
                Set<String> managed = new TreeSet<>(Arrays.asList(manager.getMemoryPoolNames()));
                Set<String> names = new TreeSet<>(pools.stream().map(MemoryPoolMXBean::getName).toList());
                System.out.println("manages them: " + managed.equals(names));
                System.out.println("a collector: " + (manager instanceof GarbageCollectorMXBean));
            }
        }
        MemoryUsage outside = ManagementFactory.getMemoryMXBean().getNonHeapMemoryUsage();
        System.out.println("in what is outside the heap: " + (outside.getUsed() >= code().getUsed() / 2));
    }

    private static void collection() {
        System.out.println("-- a collection");
        System.gc();
        Set<String> names = new TreeSet<>(ManagementFactory.getMemoryPoolMXBeans().stream()
                .map(MemoryPoolMXBean::getName).toList());
        for (GarbageCollectorMXBean collector : ManagementFactory.getGarbageCollectorMXBeans()) {
            GcInfo last = ((com.sun.management.GarbageCollectorMXBean) collector).getLastGcInfo();
            if (last != null && !(last.getMemoryUsageAfterGc().keySet().equals(names)
                    && last.getMemoryUsageBeforeGc().keySet().equals(names))) {
                System.out.println("other pools: " + last.getMemoryUsageAfterGc().keySet());
            }
        }
        System.out.println("tells of every pool");
    }
}
