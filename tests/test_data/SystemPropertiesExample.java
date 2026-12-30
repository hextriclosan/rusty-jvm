package samples.system.properties;

/**
 * The properties of the system and of the VM that a program or a library asks for to tell where
 * it runs. A property that the system does not have is null.
 */
public class SystemPropertiesExample {
    private static final String[] SAME_ON_EVERY_VM = {
        "os.name", "os.version", "os.arch", "sun.arch.abi", "sun.cpu.isalist", "sun.os.patch.level",
        "java.vm.specification.name", "java.vm.specification.vendor", "java.vm.specification.version",
        "jdk.debug", "sun.java.command", "sun.java.launcher",
        "http.proxyHost", "http.proxyPort", "https.proxyHost", "https.proxyPort", "ftp.proxyHost",
        "ftp.proxyPort", "socksProxyHost", "socksProxyPort",
    };

    public static void main(String[] args) {
        for (String name : SAME_ON_EVERY_VM) {
            System.out.println(name + " = " + System.getProperty(name));
        }

        // each VM has its own name and version
        for (String name : new String[] {"java.vm.name", "java.vm.vendor", "java.vm.version", "java.vm.info"}) {
            System.out.println("has " + name + ": " + (System.getProperty(name) != null));
        }

        // on Windows the first directory is that of the program that runs the VM
        String path = System.getProperty("java.library.path");
        boolean windows = System.getProperty("os.name").startsWith("Windows");
        System.out.println("java.library.path = " + (windows ? path.substring(path.indexOf(';')) : path));
    }
}
